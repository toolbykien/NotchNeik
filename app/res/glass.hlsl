// Kính của notch (kiểu Mờ và Lỏng, D113).
//
// Một tam giác phủ toàn bộ canvas của notch. Mỗi pixel tính khoảng cách vào
// bên trong viền notch (của `gfx::notch_segments`: cạnh trên phẳng sát mép
// màn hình, hai vai lõm, hai góc dưới bo tròn) rồi thực hiện:
//   viền    bẻ cong bản sao màn hình vào trong như thấu kính lồi: mép ngoài
//           phóng đại phần bên dưới (`core::glass::rim_offset`)
//   giữa    hiển thị bản sao đã làm mờ (hai mức mờ, pha trộn theo độ dày)
//   sắc độ  làm tối về đen vừa đủ cho chữ trắng, hoặc làm sáng về trắng vừa
//           đủ cho chữ tối trên kính sáng (D133; cả hai được chọn trên CPU và
//           pha trộn theo `lite.x`)
//   ánh sáng chạy dọc mép viền, sáng hơn ở phía cạnh hướng về nguồn sáng
//   bóng đổ  rơi bên dưới notch, sâu hơn trên các nền chuyển động
// Kiểu Mờ giống hệt nhưng không có thấu kính phóng đại, không tán sắc và
// không có vùng sắc nét sát mép. Khi không có bản sao màn hình, thân notch là
// nền khói bán trong suốt với cùng ánh sáng và bóng đổ (ứng dụng thường vẽ
// bằng kiểu Khói mà không qua shader này). Đầu ra là BGRA premultiplied.
// Trên nền sáng, kính chuyển sang hơi trắng và ứng dụng vẽ chữ tối lên trên.

Texture2D sharpTex : register(t0);
Texture2D frostLo : register(t1);
Texture2D frostHi : register(t2);
SamplerState samp : register(s0);

cbuffer Glass : register(b0)
{
    float4 body;      // trái, trên, phải, dưới (px)
    float4 shape;     // bán kính góc bo, độ rộng vai, px mỗi DIP, 1 = lấy mẫu từ bản sao
    float4 lens;      // vát mép (px), phóng đại (px), lũy thừa viền, độ pha trộn mờ (0 mịn .. 1 dày)
    float4 tint;      // rgb: nền khói; a: mức nhuộm về đen
    float4 light;     // xy: hướng ánh sáng; z: độ sáng mép; w: quầng sáng
    float4 shadow;    // alpha, tầm tỏa (px), độ rủ xuống (px), độ đục nền khói
    float4 copy;      // chiều rộng và cao bản sao (px), độ bão hòa, độ tán sắc
    float4 probe;     // x của pixel đầu tiên của đầu dò, 1 = vẽ đầu dò, lực phóng đại, độ sắc nét sát mép
    float4 origin;    // xy: tọa độ góc bản sao trong hệ pixel của cửa sổ này; z: hàng y của đầu dò
    float4 lite;      // x: mức pha trộn về nền sáng (0..1), y: mức nhuộm về trắng
};

struct VsOut
{
    float4 pos : SV_Position;
};

VsOut vs_main(uint id : SV_VertexID)
{
    VsOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// Khoảng cách (px) từ p tới mép notch, dương nếu nằm bên trong. Cạnh trên
// là mép màn hình chứ không phải kính, nên không có viền.
float inside(float2 p)
{
    float x0 = body.x, y0 = body.y, x1 = body.z, y1 = body.w;
    float r = shape.x, s = shape.y;
    if (s <= 0.0)
    {
        float2 halfSize = 0.5 * float2(x1 - x0, y1 - y0);
        float2 center = float2(x0, y0) + halfSize;
        float rr = min(r, min(halfSize.x, halfSize.y));
        float2 q = abs(p - center) - (halfSize - rr);
        float distOut = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rr;
        return -distOut;
    }
    if (p.y > y1 - r && p.x < x0 + r)
        return r - length(p - float2(x0 + r, y1 - r));
    if (p.y > y1 - r && p.x > x1 - r)
        return r - length(p - float2(x1 - r, y1 - r));
    float d = y1 - p.y;
    // Cạnh thân gần phía trên, mép là cung lõm của vai; ra ngoài mũi vai
    // thì không còn notch.
    float dl = p.x - x0;
    float dr = x1 - p.x;
    if (p.y < y0 + s)
    {
        dl = p.x <= x0 - s ? -length(p - float2(x0 - s, y0)) : length(p - float2(x0 - s, y0 + s)) - s;
        dr = p.x >= x1 + s ? -length(p - float2(x1 + s, y0)) : length(p - float2(x1 + s, y0 + s)) - s;
    }
    return min(d, min(dl, dr));
}

// Đầu dò: bốn pixel ở hàng trên cùng, đều mang màu kính của pixel đầu
// tiên, dịch chuyển theo các bước này (mỗi bước 1/255). Quá nhỏ để nhìn thấy,
// nhưng đủ chính xác để nếu xuất hiện trong bản sao màn hình thì biết Windows
// đã chụp cả notch vào bản sao của chính nó (glass.rs `probe_in`).
float3 probeStep(int k)
{
    if (k == 1) return float3(2.0, -1.0, 1.0);
    if (k == 2) return float3(-1.0, 2.0, -1.0);
    if (k == 3) return float3(1.0, 1.0, -2.0);
    return float3(0.0, 0.0, 0.0);
}

float4 ps_main(VsOut i) : SV_Target
{
    float2 p = i.pos.xy;
    int k = -1;
    if (probe.y > 0.5 && p.y >= origin.z && p.y < origin.z + 1.0 && p.x >= probe.x && p.x < probe.x + 4.0)
    {
        k = (int)(p.x - probe.x);
        p.x = probe.x + 0.5;
    }
    float d = inside(p);
    float cov = saturate(d + 0.5);

    // Bóng đổ: đường viền dịch xuống dưới một chút, mờ dần trong phạm vi `shadow.y`.
    float ds = inside(p - float2(0.0, shadow.z));
    float fall = 1.0 - saturate(-ds / max(shadow.y, 1.0));
    float sh = shadow.x * (ds >= 0.0 ? 1.0 : fall * fall);
    if (cov <= 0.0)
        return float4(0.0, 0.0, 0.0, sh);

    float2 g = float2(inside(p + float2(1.0, 0.0)) - inside(p - float2(1.0, 0.0)), inside(p + float2(0.0, 1.0)) - inside(p - float2(0.0, 1.0)));
    float gl = length(g);
    float2 nin = gl > 1e-4 ? g / gl : float2(0.0, -1.0);
    float x = saturate(d / max(lens.x, 1.0));
    float m = lens.y * pow(1.0 - x, lens.z) * probe.z;
    float w = pow(1.0 - x, 1.3) * probe.w;

    float3 col;
    float bodyA = 1.0;
    if (shape.w > 0.5)
    {
        float2 inv = 1.0 / copy.xy;
        float2 o = nin * m;
        float2 q = p - origin.xy;
        float disp = copy.w;
        float3 sharp = float3(
            sharpTex.Sample(samp, (q + o * (1.0 - disp)) * inv).r,
            sharpTex.Sample(samp, (q + o) * inv).g,
            sharpTex.Sample(samp, (q + o * (1.0 + disp)) * inv).b);
        float2 uv = (q + o) * inv;
        float3 frost = lerp(frostLo.Sample(samp, uv).rgb, frostHi.Sample(samp, uv).rgb, lens.w);
        float3 mat = lerp(frost, sharp, w);
        float l = dot(mat, float3(0.2126, 0.7152, 0.0722));
        mat = saturate(l + (mat - l) * copy.z);
        mat = saturate(mat * (1.0 + 0.10 * w));
        float3 dark = mat * (1.0 - tint.a);
        float3 pale = lerp(mat, float3(0.985, 0.985, 0.985), lite.y);
        col = lerp(dark, pale, lite.x);
    }
    else
    {
        // Sáng hơn một chút về phía trên, như ánh sáng hắt lên mặt kính.
        col = tint.rgb;
        float sheen = saturate(1.0 - (p.y - body.y) / max(body.w - body.y, 1.0));
        col = lerp(col, float3(1.0, 1.0, 1.0), 0.07 * sheen);
        bodyA = shadow.w;
    }

    // Ánh sáng dọc mép viền (cạnh được chiếu sáng và phản xạ đối diện bên
    // trong) cùng quầng sáng dịu ngay sát bên trong viền.
    float2 nout = -nin;
    float dl = dot(nout, light.xy);
    float facing = pow(max(dl, 0.0), 2.0) + 0.85 * pow(max(-dl, 0.0), 2.0);
    float px = shape.z;
    float rim = saturate(1.0 - (d - 1.0) / (1.7 * px)) * (0.30 + 0.70 * facing) * light.z;
    float glow = exp(-max(d - 1.0, 0.0) / (lerp(4.0, 7.0, lens.w) * px)) * light.w;
    float la = saturate(rim + glow);

    if (k >= 0)
    {
        // Làm tròn về bậc nguyên 8-bit trước để mỗi bước dịch rơi vào đúng mức.
        col = col * (1.0 - la) + la;
        col = (round(saturate(col) * 255.0) + probeStep(k)) / 255.0;
        return float4(col, 1.0);
    }
    // Thân notch (bán trong suốt nếu là nền khói) và lớp ánh sáng phủ lên trên.
    float a = (bodyA * (1.0 - la) + la) * cov;
    float3 pm = (col * bodyA * (1.0 - la) + la) * cov;
    return float4(pm, a + sh * (1.0 - a));
}
