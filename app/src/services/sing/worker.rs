//! Tiến trình con `--sing-worker`:
//! `notchneik.exe --sing-worker <runtime_dir> <model_path> <model_id> <ep> <threads>`
//! - Chỉ tiến trình con này mới nạp động `onnxruntime.dll` (và `DirectML.dll` trên GPU Windows)
//!   cùng mô hình MDX-Net vào bộ nhớ; tiến trình chính hoàn toàn không liên kết tĩnh hay giữ RAM.
//! - Chạy STFT phản xạ tâm (`reflect-pad`), cửa sổ Hann tuần hoàn, xoá 3 bin hạ âm/DC (`0..3`),
//!   suy luận ONNX (GPU DirectML hoặc CPU đa luồng) và trích xuất chính xác **kênh giọng hát (Vocal)**
//!   để luồng âm thanh trừ mẫu khớp pha 100% (`x - gain * vocal`).
//! - Lấy mẫu lại bù trễ pha bằng 0 (`rubato::Fft` với `FixedSync::Both`) khi bài hát khác `44.1 kHz`.

use super::client::ExecutionBackend;
use super::{install, proto, SingModel, HOP_SIZE, MODEL_SAMPLE_RATE};
use ort::session::Session;
use ort::value::Tensor;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const WORKER_CLI_FLAG: &str = "--sing-worker";

pub fn is_sing_worker_cli(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == WORKER_CLI_FLAG)
}

pub fn run_sing_worker_cli(args: &[String]) -> i32 {
    if !is_sing_worker_cli(args) {
        return 2;
    }
    match worker_main(&args[1..]) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("sing worker failed: {err}");
            let _ = proto::write_worker_error(&mut std::io::stdout().lock(), &err);
            1
        }
    }
}

fn worker_main(args: &[String]) -> Result<(), String> {
    let [rt_dir, model_file, model_id, ep_arg, threads_arg] = args else {
        return Err(format!(
            "usage: {WORKER_CLI_FLAG} <runtime_dir> <model_file> <model_id> <ep> <threads>"
        ));
    };
    let runtime_path = PathBuf::from(rt_dir);
    let model_spec = super::find_model(model_id).ok_or_else(|| format!("unknown sing model '{model_id}'"))?;
    let backend = ExecutionBackend::from_cli(ep_arg).ok_or_else(|| format!("unknown backend '{ep_arg}'"))?;
    let threads: usize = threads_arg.parse().unwrap_or(2).clamp(1, 8);

    let mut runner = MdxVocalExtractor::load(&runtime_path, Path::new(model_file), model_spec, backend, threads)?;
    let mut stdout = BufWriter::with_capacity(1 << 20, std::io::stdout().lock());
    proto::write_worker_ready(&mut stdout, backend.code()).map_err(|e| e.to_string())?;

    let mut stdin = BufReader::with_capacity(1 << 20, std::io::stdin().lock());
    while let Some((sample_rate, left, right)) = proto::read_segment_request(&mut stdin).map_err(|e| e.to_string())? {
        let (voc_l, voc_r) = extract_segment_vocals(&mut runner, sample_rate, &left, &right)?;
        proto::write_vocal_response(&mut stdout, &voc_l, &voc_r).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn extract_segment_vocals(
    runner: &mut MdxVocalExtractor,
    sample_rate: u32,
    left: &[f32],
    right: &[f32],
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let n_frames = left.len();
    if n_frames == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let seg_44k = runner.segment_len();
    let (mut in_l, mut in_r) = if sample_rate == MODEL_SAMPLE_RATE {
        (left.to_vec(), right.to_vec())
    } else {
        resample_stereo_zero_lag(left, right, sample_rate, MODEL_SAMPLE_RATE)?
    };
    in_l.resize(seg_44k, 0.0);
    in_r.resize(seg_44k, 0.0);

    let (mut voc_l, mut voc_r) = runner.infer_vocals(&in_l, &in_r)?;
    if sample_rate != MODEL_SAMPLE_RATE {
        let valid_44k = ((n_frames as u64 * MODEL_SAMPLE_RATE as u64).div_ceil(sample_rate as u64) as usize + 64).min(seg_44k);
        (voc_l, voc_r) = resample_stereo_zero_lag(&voc_l[..valid_44k], &voc_r[..valid_44k], MODEL_SAMPLE_RATE, sample_rate)?;
    }
    voc_l.resize(n_frames, 0.0);
    voc_r.resize(n_frames, 0.0);
    Ok((voc_l, voc_r))
}

/// Lấy mẫu lại Stereo đối xứng bù trễ pha bằng 0 (`rubato::Fft` với `FixedSync::Both`),
/// đảm bảo kênh giọng hát khớp tuyệt đối tới đúng từng mẫu (`lag = 0`) với bản thu gốc.
pub fn resample_stereo_zero_lag(left: &[f32], right: &[f32], from_rate: u32, to_rate: u32) -> Result<(Vec<f32>, Vec<f32>), String> {
    use rubato::Resampler;
    let frames = left.len();
    if frames == 0 || from_rate == to_rate {
        return Ok((left.to_vec(), right.to_vec()));
    }
    let mut interleaved = Vec::with_capacity(frames * 2);
    for (&l, &r) in left.iter().zip(right.iter()) {
        interleaved.push(l);
        interleaved.push(r);
    }
    let mut fft_resampler = rubato::Fft::<f32>::new(from_rate as usize, to_rate as usize, 1024, 2, rubato::FixedSync::Both)
        .map_err(|e| format!("resampler init: {e}"))?;
    let view = rubato::audioadapter_buffers::direct::InterleavedSlice::new(&interleaved, 2, frames)
        .map_err(|e| format!("resampler slice: {e}"))?;
    let mut out_inter = fft_resampler
        .process_all(&view, frames, None)
        .map_err(|e| format!("resampler run: {e}"))?
        .take_data();

    let target_frames = (frames as u64 * to_rate as u64).div_ceil(from_rate as u64) as usize;
    out_inter.truncate(target_frames * 2);
    let mut out_l = Vec::with_capacity(out_inter.len() / 2);
    let mut out_r = Vec::with_capacity(out_inter.len() / 2);
    for pair in out_inter.as_chunks::<2>().0 {
        out_l.push(pair[0]);
        out_r.push(pair[1]);
    }
    Ok((out_l, out_r))
}

struct MdxVocalExtractor {
    session: Session,
    spec: &'static SingModel,
    fft_fwd: Arc<dyn RealToComplex<f32>>,
    fft_inv: Arc<dyn ComplexToReal<f32>>,
    hann_win: Vec<f32>,
    input_name: String,
    output_name: String,
}

impl MdxVocalExtractor {
    fn load(
        runtime_dir: &Path,
        model_file: &Path,
        spec: &'static SingModel,
        backend: ExecutionBackend,
        threads: usize,
    ) -> Result<Self, String> {
        let ort_dll = runtime_dir.join(install::ORT_DLL_NAME);
        if backend == ExecutionBackend::DirectMl {
            ort::util::preload_dylib(runtime_dir.join("DirectML.dll")).map_err(|e| format!("preload DirectML.dll: {e}"))?;
        }
        let env = ort::init_from(&ort_dll)
            .map_err(|e| format!("load {}: {e}", ort_dll.display()))?
            .with_name("notchneik-sing")
            .build()
            .map_err(|e| format!("ort env: {e}"))?;

        let map_sb = |e: ort::Error<ort::session::builder::SessionBuilder>| e.to_string();
        let mut builder = Session::builder(&env)
            .map_err(|e| e.to_string())?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
            .map_err(map_sb)?
            .with_dimension_override("batch_size", 1)
            .map_err(map_sb)?;

        builder = match backend {
            #[cfg(windows)]
            ExecutionBackend::DirectMl => builder
                .with_memory_pattern(false)
                .map_err(map_sb)?
                .with_parallel_execution(false)
                .map_err(map_sb)?
                .with_execution_providers([ort::ep::DirectML::default().build().error_on_failure()])
                .map_err(map_sb)?,
            _ => builder
                .with_intra_threads(threads)
                .map_err(map_sb)?
                .with_inter_threads(1)
                .map_err(map_sb)?
                .with_intra_op_spinning(false)
                .map_err(map_sb)?,
        };

        let session = builder
            .commit_from_file(model_file)
            .map_err(|e| format!("commit model {}: {e}", model_file.display()))?;
        let input_name = session
            .inputs()
            .first()
            .ok_or_else(|| "MDX model has no inputs".to_string())?
            .name()
            .to_string();
        let output_name = session
            .outputs()
            .first()
            .ok_or_else(|| "MDX model has no outputs".to_string())?
            .name()
            .to_string();

        let n_fft = spec.n_fft;
        let mut planner = RealFftPlanner::<f32>::new();
        let hann_win: Vec<f32> = (0..n_fft).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n_fft as f32).cos()).collect();

        Ok(Self {
            session,
            spec,
            fft_fwd: planner.plan_fft_forward(n_fft),
            fft_inv: planner.plan_fft_inverse(n_fft),
            hann_win,
            input_name,
            output_name,
        })
    }

    fn segment_len(&self) -> usize {
        self.spec.segment_len()
    }

    fn forward_stft_flat(&self, signal: &[f32], out_bins: &mut Vec<Complex32>) {
        let n_fft = self.spec.n_fft;
        let dim_f = self.spec.dim_f;
        let dim_t = self.spec.dim_t;
        let pad = n_fft / 2;
        let len_i = signal.len() as i64;
        let max_i = (len_i - 1).max(0);

        let mut reflected = Vec::with_capacity(signal.len() + 2 * pad);
        for idx in 0..(signal.len() + 2 * pad) {
            let raw = idx as i64 - pad as i64;
            let r = if raw < 0 {
                -raw
            } else if raw >= len_i {
                2 * max_i - raw
            } else {
                raw
            };
            reflected.push(signal[r.clamp(0, max_i) as usize]);
        }

        out_bins.clear();
        out_bins.resize(dim_t * dim_f, Complex32::new(0.0, 0.0));
        let mut time_buf = self.fft_fwd.make_input_vec();
        let mut freq_buf = self.fft_fwd.make_output_vec();

        for t in 0..dim_t {
            let base = t * HOP_SIZE;
            for (k, dst) in time_buf.iter_mut().enumerate() {
                *dst = reflected[base + k] * self.hann_win[k];
            }
            let _ = self.fft_fwd.process(&mut time_buf, &mut freq_buf);
            let dst_row = &mut out_bins[t * dim_f..(t + 1) * dim_f];
            dst_row.copy_from_slice(&freq_buf[..dim_f]);
            // Chuẩn UVR MDX-Net: xoá 3 bin tần số cực thấp đầu tiên (`0..3`: DC & hạ âm < 12 Hz).
            for b in dst_row.iter_mut().take(3) {
                *b = Complex32::new(0.0, 0.0);
            }
        }
    }

    fn inverse_stft_flat(&self, frames_flat: &[Complex32], out_len: usize) -> Vec<f32> {
        let n_fft = self.spec.n_fft;
        let dim_f = self.spec.dim_f;
        let dim_t = self.spec.dim_t;
        let pad = n_fft / 2;
        let total = out_len + 2 * pad + n_fft;
        let mut ola = vec![0.0f32; total];
        let mut win_sq = vec![0.0f32; total];
        let mut freq_in = self.fft_inv.make_input_vec();
        let mut time_out = self.fft_inv.make_output_vec();
        let inv_scale = 1.0 / (n_fft as f32);

        for t in 0..dim_t {
            freq_in.fill(Complex32::new(0.0, 0.0));
            freq_in[..dim_f].copy_from_slice(&frames_flat[t * dim_f..(t + 1) * dim_f]);
            freq_in[0].im = 0.0;
            let _ = self.fft_inv.process(&mut freq_in, &mut time_out);
            let base = t * HOP_SIZE;
            for k in 0..n_fft {
                let w = self.hann_win[k];
                ola[base + k] += time_out[k] * inv_scale * w;
                win_sq[base + k] += w * w;
            }
        }
        (0..out_len).map(|i| ola[i + pad] / win_sq[i + pad].max(1e-8)).collect()
    }

    fn infer_vocals(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        let (dim_f, dim_t) = (self.spec.dim_f, self.spec.dim_t);
        let mut spec_l = Vec::new();
        let mut spec_r = Vec::new();
        self.forward_stft_flat(left, &mut spec_l);
        self.forward_stft_flat(right, &mut spec_r);

        let plane = dim_f * dim_t;
        let mut input_data = vec![0.0f32; 4 * plane];
        for (ch, spec) in [&spec_l, &spec_r].iter().enumerate() {
            let re_base = (2 * ch) * plane;
            let im_base = (2 * ch + 1) * plane;
            for t in 0..dim_t {
                let row = &spec[t * dim_f..(t + 1) * dim_f];
                for (f, c) in row.iter().enumerate() {
                    let off = f * dim_t + t;
                    input_data[re_base + off] = c.re;
                    input_data[im_base + off] = c.im;
                }
            }
        }

        let input_tensor = Tensor::from_array(([1usize, 4, dim_f, dim_t], input_data)).map_err(|e| format!("ort tensor: {e}"))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => input_tensor])
            .map_err(|e| format!("ort run: {e}"))?;
        let pred_vec = outputs[self.output_name.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("ort extract: {e}"))?
            .1
            .to_vec();
        drop(outputs);

        if pred_vec.len() != 4 * plane {
            return Err(format!("unexpected MDX output size {} (expected {})", pred_vec.len(), 4 * plane));
        }

        let comp = self.spec.compensate;
        let out_len = left.len();
        let primary_voc = self.spec.primary_vocals;
        let mut voc_bins = vec![Complex32::new(0.0, 0.0); dim_t * dim_f];

        let mut reconstruct = |ch: usize, in_spec: &[Complex32]| -> Vec<f32> {
            let re_base = (2 * ch) * plane;
            let im_base = (2 * ch + 1) * plane;
            for t in 0..dim_t {
                let dst_row = &mut voc_bins[t * dim_f..(t + 1) * dim_f];
                let src_row = &in_spec[t * dim_f..(t + 1) * dim_f];
                for f in 0..dim_f {
                    let off = f * dim_t + t;
                    let scaled = Complex32::new(pred_vec[re_base + off], pred_vec[im_base + off]) * comp;
                    dst_row[f] = if primary_voc { scaled } else { src_row[f] - scaled };
                }
            }
            self.inverse_stft_flat(&voc_bins, out_len)
        };

        let voc_l = reconstruct(0, &spec_l);
        let voc_r = reconstruct(1, &spec_r);
        Ok((voc_l, voc_r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_lag_resampling_preserves_phase_alignment() {
        let frames_48k = 48_000usize;
        let wave: Vec<f32> = (0..frames_48k)
            .map(|i| (i as f32 * 2.0 * PI * 440.0 / 48_000.0).sin() * 0.5)
            .collect();
        let (down_l, down_r) = resample_stereo_zero_lag(&wave, &wave, 48_000, MODEL_SAMPLE_RATE).unwrap();
        assert_eq!(down_l.len(), 44_100);
        assert_eq!(down_l, down_r);

        let (back_l, _) = resample_stereo_zero_lag(&down_l, &down_r, MODEL_SAMPLE_RATE, 48_000).unwrap();
        assert_eq!(back_l.len(), frames_48k);

        let lag_error = |lag: i64| -> f32 {
            (1000..frames_48k - 1000)
                .map(|i| (back_l[i] - wave[(i as i64 + lag) as usize]).abs())
                .sum()
        };
        let best_lag = (-20..=20).min_by(|a, b| lag_error(*a).total_cmp(&lag_error(*b))).unwrap();
        assert_eq!(best_lag, 0, "resampler introduced non-zero phase lag");
        assert!(
            lag_error(0) / ((frames_48k - 2000) as f32) < 1e-3,
            "resampler amplitude error too high"
        );
    }
}
