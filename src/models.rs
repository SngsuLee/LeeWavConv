use std::path::PathBuf;

/// WAV 인코딩 방식 (wFormatTag)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Encoding {
    /// PCM 비압축 정수 (WAVE_FORMAT_PCM = 1)
    Pcm,
    /// IEEE 부동소수 (WAVE_FORMAT_IEEE_FLOAT = 3)
    IeeeFloat,
}

impl Encoding {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Encoding::IeeeFloat,
            _ => Encoding::Pcm,
        }
    }
}

impl Default for Encoding {
    fn default() -> Self {
        Encoding::Pcm
    }
}

/// 샘플당 비트 수 (bits_per_sample)
/// IEEE Float 인코딩을 선택하면 실제 출력은 항상 32비트로 고정됩니다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleBits {
    B16,
    B24,
    B32,
}

impl SampleBits {
    pub fn bits(&self) -> u16 {
        match self {
            SampleBits::B16 => 16,
            SampleBits::B24 => 24,
            SampleBits::B32 => 32,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            0 => SampleBits::B16,
            1 => SampleBits::B24,
            2 => SampleBits::B32,
            _ => SampleBits::B16,
        }
    }
}

impl Default for SampleBits {
    fn default() -> Self {
        SampleBits::B16
    }
}

#[derive(Debug, Clone)]
pub struct AudioOptions {
    pub sample_rate: Option<u32>,
    pub encoding: Encoding,
    pub sample_bits: SampleBits,
    pub channels: Option<u16>,
    pub volume: f32,
    /// 쉐이프드 디더링: PCM 정수 인코딩 시 양자화 오차를 고주파로 밀어내는 노이즈 쉐이핑 활성화
    pub dither: bool,
}

impl Default for AudioOptions {
    fn default() -> Self {
        Self {
            sample_rate: None,
            encoding: Encoding::Pcm,
            sample_bits: SampleBits::B16,
            channels: None,
            volume: 1.0,
            dither: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConversionStatus {
    Pending,
    Converting,
    Completed,
    Error,
}

impl ConversionStatus {
    pub fn label(&self) -> &'static str {
        match self {
            ConversionStatus::Pending => "대기",
            ConversionStatus::Converting => "변환중...",
            ConversionStatus::Completed => "완료",
            ConversionStatus::Error => "오류",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConversionItem {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub status: ConversionStatus,
    pub error_message: Option<String>,
}

impl ConversionItem {
    pub fn new(input_path: PathBuf) -> Self {
        let output_path = input_path.with_extension("wav");
        Self {
            input_path,
            output_path,
            status: ConversionStatus::Pending,
            error_message: None,
        }
    }

    pub fn file_name(&self) -> String {
        self.input_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "???".to_string())
    }

    pub fn output_file_name(&self) -> String {
        self.output_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "???".to_string())
    }
}

/// Sample rate option for GUI combo box.
/// Index 0 = keep original, 1..N = specific rates.
pub const SAMPLE_RATES: &[(& str, Option<u32>)] = &[
    ("원본 유지", None),
    ("8,000 Hz", Some(8000)),
    ("11,025 Hz", Some(11025)),
    ("22,050 Hz", Some(22050)),
    ("44,100 Hz (CD)", Some(44100)),
    ("48,000 Hz (DVD)", Some(48000)),
    ("96,000 Hz", Some(96000)),
];

pub const CHANNEL_OPTIONS: &[(&str, Option<u16>)] = &[
    ("원본 유지", None),
    ("Mono", Some(1)),
    ("Stereo", Some(2)),
];

/// Status update sent from worker thread to UI thread.
#[derive(Debug, Clone)]
pub struct StatusUpdate {
    pub index: usize,
    pub status: ConversionStatus,
    pub error_message: Option<String>,
}

/// 지정한 인덱스 위치의 항목들을 벡터에서 제거한다.
///
/// `desc_indices`는 **내림차순 정렬**(높은 인덱스 먼저)이어야 한다.
/// 그래야 앞 항목 제거 후에도 뒤쪽 인덱스가 여전히 유효하다.
///
/// 범위를 벗어난 인덱스는 조용히 무시한다.
pub fn remove_items_at(items: &mut Vec<ConversionItem>, desc_indices: &[usize]) {
    for &idx in desc_indices {
        if idx < items.len() {
            items.remove(idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_conversion_item_new() {
        let item = ConversionItem::new(PathBuf::from(r"C:\Music\song.mp3"));
        assert_eq!(item.output_path, PathBuf::from(r"C:\Music\song.wav"));
        assert_eq!(item.status, ConversionStatus::Pending);
        assert!(item.error_message.is_none());
    }

    #[test]
    fn test_conversion_item_uppercase_ext() {
        let item = ConversionItem::new(PathBuf::from(r"C:\Music\song.MP3"));
        assert_eq!(item.output_path, PathBuf::from(r"C:\Music\song.wav"));
    }

    #[test]
    fn test_file_name() {
        let item = ConversionItem::new(PathBuf::from(r"C:\Music\my song (2).mp3"));
        assert_eq!(item.file_name(), "my song (2).mp3");
        assert_eq!(item.output_file_name(), "my song (2).wav");
    }

    #[test]
    fn test_encoding_from_index() {
        assert_eq!(Encoding::from_index(0), Encoding::Pcm);
        assert_eq!(Encoding::from_index(1), Encoding::IeeeFloat);
        assert_eq!(Encoding::from_index(99), Encoding::Pcm);
    }

    #[test]
    fn test_sample_bits_bits() {
        assert_eq!(SampleBits::B16.bits(), 16);
        assert_eq!(SampleBits::B24.bits(), 24);
        assert_eq!(SampleBits::B32.bits(), 32);
    }

    #[test]
    fn test_sample_bits_from_index() {
        assert_eq!(SampleBits::from_index(0), SampleBits::B16);
        assert_eq!(SampleBits::from_index(1), SampleBits::B24);
        assert_eq!(SampleBits::from_index(2), SampleBits::B32);
        assert_eq!(SampleBits::from_index(99), SampleBits::B16);
    }

    #[test]
    fn test_audio_options_default() {
        let opts = AudioOptions::default();
        assert_eq!(opts.sample_rate, None);
        assert_eq!(opts.encoding, Encoding::Pcm);
        assert_eq!(opts.sample_bits, SampleBits::B16);
        assert_eq!(opts.channels, None);
        assert_eq!(opts.volume, 1.0);
        assert!(opts.dither);
    }

    #[test]
    fn test_conversion_status_labels() {
        assert_eq!(ConversionStatus::Pending.label(), "대기");
        assert_eq!(ConversionStatus::Converting.label(), "변환중...");
        assert_eq!(ConversionStatus::Completed.label(), "완료");
        assert_eq!(ConversionStatus::Error.label(), "오류");
    }

    // ── remove_items_at 테스트 ──────────────────────────────────────
    // on_remove_selected의 데이터 로직을 검증한다.
    // GUI 없이 순수 Vec 조작만 테스트하므로 RefCell 재진입 없음.

    fn make_items(names: &[&str]) -> Vec<ConversionItem> {
        names
            .iter()
            .map(|n| ConversionItem::new(PathBuf::from(format!("{n}.mp3"))))
            .collect()
    }

    #[test]
    fn test_remove_items_at_last_removes_correctly() {
        // 마지막 항목 제거
        let mut items = make_items(&["a", "b", "c"]);
        remove_items_at(&mut items, &[2]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].file_name(), "a.mp3");
        assert_eq!(items[1].file_name(), "b.mp3");
    }

    #[test]
    fn test_remove_items_at_first_and_last() {
        // 양 끝 제거 – 내림차순 [2, 0]
        let mut items = make_items(&["a", "b", "c"]);
        remove_items_at(&mut items, &[2, 0]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].file_name(), "b.mp3");
    }

    #[test]
    fn test_remove_items_at_all() {
        // 전체 제거 – 내림차순 [4, 3, 2, 1, 0]
        let mut items = make_items(&["a", "b", "c", "d", "e"]);
        remove_items_at(&mut items, &[4, 3, 2, 1, 0]);
        assert!(items.is_empty());
    }

    #[test]
    fn test_remove_items_at_middle() {
        // 가운데 제거 – 내림차순 [3, 1]
        let mut items = make_items(&["a", "b", "c", "d", "e"]);
        remove_items_at(&mut items, &[3, 1]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].file_name(), "a.mp3");
        assert_eq!(items[1].file_name(), "c.mp3");
        assert_eq!(items[2].file_name(), "e.mp3");
    }

    #[test]
    fn test_remove_items_at_empty_selection() {
        // 선택 없음 → 변경 없음
        let mut items = make_items(&["a", "b"]);
        remove_items_at(&mut items, &[]);
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn test_remove_items_at_out_of_bounds_ignored() {
        // 범위 초과 인덱스는 무시
        let mut items = make_items(&["a", "b"]);
        remove_items_at(&mut items, &[999, 1]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].file_name(), "a.mp3");
    }

    #[test]
    fn test_remove_items_preserves_status() {
        // 제거 후 남은 항목의 상태가 유지되는지 확인
        let mut items = make_items(&["a", "b", "c"]);
        items[1].status = ConversionStatus::Completed;
        remove_items_at(&mut items, &[0, 2]); // 내림차순: [2, 0]
        // 실제로는 on_remove_selected에서 이미 sort_unstable_by로 내림차순 정렬 후 호출
        // 여기서는 [0, 2]로 호출하므로 items[0]("a") 먼저 제거 → index 2 무효
        // → items에 "b"(Completed), "c"가 남음
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].file_name(), "b.mp3");
        assert_eq!(items[0].status, ConversionStatus::Completed);
    }
}
