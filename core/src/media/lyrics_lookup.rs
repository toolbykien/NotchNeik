//! Lộ trình tìm lời bài hát: các bước cần thực hiện và thứ tự của chúng.
//! Dịch vụ `lyrics` của app sẽ thực thi chúng (bộ nhớ đệm trên đĩa, yêu cầu
//! tới LRCLIB) và dừng ở bước đầu tiên trả về kết quả dùng được.

use crate::lrclib::{title_guesses, TrackQuery};

/// Một bước trong quá trình tìm kiếm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Bộ nhớ đệm trên đĩa của truy vấn đã chuẩn hóa.
    Cache,
    /// `GET /api/get` với tên bài, nghệ sĩ và thời lượng; có hoặc không có album.
    Get { with_album: bool },
    /// `GET /api/search` theo tên bài và nghệ sĩ, chọn kết quả khớp nhất.
    Search,
    /// `GET /api/search` chỉ theo tên bài; chỉ nhận kết quả có ghi nhận một
    /// trong các nghệ sĩ (`lrclib::best_title_match`, D119).
    SearchTitle,
    /// `/api/search` với cách diễn giải thay thế thứ n của tiêu đề video
    /// (`lrclib::title_guesses`: "Nghệ sĩ - Bài hát", "Bài hát - Nghệ sĩ").
    Guess(usize),
}

/// Các bước cho `query`, theo thứ tự. Bước kèm album chỉ có khi có album; các
/// cách đoán tiêu đề thay thế chỉ áp dụng cho trình duyệt (tab trình duyệt báo
/// tiêu đề video với tên kênh làm nghệ sĩ).
pub fn lookup_plan(query: &TrackQuery, browser: bool) -> Vec<Step> {
    let mut plan = vec![Step::Cache];
    if !query.album.trim().is_empty() {
        plan.push(Step::Get { with_album: true });
    }
    plan.push(Step::Get { with_album: false });
    plan.push(Step::Search);
    if !query.artist.trim().is_empty() {
        plan.push(Step::SearchTitle);
    }
    if browser {
        plan.extend((0..title_guesses(query).len()).map(Step::Guess));
    } else if !query.artist.trim().is_empty() && crate::lrclib::title_before_translation(&query.title).is_some() {
        // Thử thêm tên bài gốc đã bỏ phần dịch/phiên âm trong ngoặc hoặc sau dấu gạch ngang.
        if !title_guesses(query).is_empty() {
            plan.push(Step::Guess(0));
        }
    }
    plan
}

/// Thời lượng ngắn nhất để tìm lời: ngắn hơn là thông báo, nhạc hiệu hoặc quảng cáo.
pub const MIN_SONG_S: f64 = 45.0;

/// Có đáng tìm lời cho nội dung đang phát hay không (O3): phải có tên bài, kèm
/// nghệ sĩ hoặc tiêu đề video dạng "Nghệ sĩ - Bài hát", và không có thời lượng
/// đã biết ngắn hơn [`MIN_SONG_S`]. Những âm thanh khác (tiếng thông báo trên
/// trình duyệt, clip ngắn) sẽ không tốn lượt gọi API.
pub fn worth_lookup(title: &str, artist: &str, duration_s: Option<f64>) -> bool {
    let title = title.trim();
    if title.is_empty() || duration_s.is_some_and(|d| d > 0.0 && d < MIN_SONG_S) {
        return false;
    }
    !artist.trim().is_empty() || title.contains(" - ") || title.contains(" – ") || title.contains(" — ") || title.contains('|')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(title: &str, artist: &str, album: &str) -> TrackQuery {
        TrackQuery {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_s: 200,
        }
    }

    #[test]
    fn only_what_looks_like_a_song_is_worth_a_lookup() {
        // Âm thanh thông báo trên trình duyệt: 10 giây và không có nghệ sĩ.
        assert!(!worth_lookup("(29) WhatsApp", "", Some(10.0)));
        assert!(!worth_lookup("Intro", "Band", Some(30.0)), "ngắn hơn 45 giây");
        assert!(worth_lookup("Song", "Band", Some(200.0)));
        assert!(worth_lookup("Song", "Band", None), "thời lượng có thể đến sau");
        // Không có nghệ sĩ thì chấp nhận tiêu đề video dạng "Nghệ sĩ - Bài hát".
        assert!(worth_lookup("Queen - Bohemian Rhapsody", "", None));
        assert!(!worth_lookup("Mi vídeo", "  ", None));
        assert!(!worth_lookup("   ", "Band", Some(200.0)));
    }

    #[test]
    fn plan_skips_the_album_step_without_an_album_and_guesses_only_for_browsers() {
        assert_eq!(
            lookup_plan(&q("Song", "Band", ""), false),
            vec![Step::Cache, Step::Get { with_album: false }, Step::Search, Step::SearchTitle]
        );
        // Không có nghệ sĩ thì không có gì để đối chiếu khi tìm chỉ theo tên bài.
        assert!(!lookup_plan(&q("Song", "", ""), false).contains(&Step::SearchTitle));
        let with_album = lookup_plan(&q("Song", "Band", "LP"), false);
        assert_eq!(
            with_album,
            vec![
                Step::Cache,
                Step::Get { with_album: true },
                Step::Get { with_album: false },
                Step::Search,
                Step::SearchTitle
            ]
        );
        // Trình duyệt có tiêu đề video "Nghệ sĩ - Bài hát" sẽ thử cả hai cách đọc.
        let browser = lookup_plan(&q("Band - Song (Official Video)", "Channel", ""), true);
        let guess_count = title_guesses(&q("Band - Song (Official Video)", "Channel", "")).len();
        assert!(guess_count >= 2);
        let expected_guesses: Vec<Step> = (0..guess_count).map(Step::Guess).collect();
        assert_eq!(browser.iter().filter(|s| matches!(s, Step::Guess(_))).count(), guess_count);
        assert!(browser.ends_with(&expected_guesses));
        // Không có dấu gạch nối trong tiêu đề thì không có cách đoán thay thế, kể cả trên trình duyệt.
        assert_eq!(
            lookup_plan(&q("Song", "Channel", ""), true),
            vec![Step::Cache, Step::Get { with_album: false }, Step::Search, Step::SearchTitle]
        );
    }
}
