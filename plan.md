# LeeWavConv — MP3 → WAV 변환기 설계문서

## 1. 프로젝트 개요

MP3 파일을 WAV 파일로 변환하는 경량 Windows 데스크톱 GUI 애플리케이션.
**외부 의존성(ffmpeg 등) 없이** 순수 Rust 라이브러리만으로 디코딩/인코딩을 수행하며,
드래그 앤 드롭으로 파일을 추가하고 오디오 옵션을 설정한 뒤 일괄 변환한다.

### 1.1 설계 원칙

- **최소 실행 오버헤드**: 런타임·GC·VM 없음. 네이티브 바이너리 직접 실행.
- **외부 의존성 제로**: ffmpeg 설치 불필요. MP3 디코더·WAV 인코더 모두 내장.
- **단일 EXE 배포**: 하나의 `.exe` 파일만으로 어느 Windows PC에서든 즉시 실행.
- **심플 UI**: Win32 네이티브 컨트롤 사용. GPU 불필요, 메모리 최소 사용.

---

## 2. 기술 스택

| 항목 | 선택 | 이유 |
|------|------|------|
| **언어** | Rust (2024 edition) | 제로코스트 추상화, GC 없음, 최고 수준 런타임 성능 |
| **UI 프레임워크** | `native-windows-gui` (nwg) 1.0 | Win32 API 직접 래핑. GPU 불필요, 메모리 최소, 느린 PC에 최적 |
| **MP3 디코더** | `minimp3` (Rust 바인딩) | 단일 C 헤더 기반 초경량 디코더. ~12KB. 가장 빠른 MP3 디코딩 |
| **WAV 인코더** | `hound` 3.x | 순수 Rust WAV 리더/라이터. 다양한 비트뎁스/포맷 지원 |
| **리샘플링** | `rubato` 0.16 | 순수 Rust 고품질 리샘플러. SIMD 최적화 |
| **빌드 도구** | Cargo | Rust 표준 빌드 시스템 |
| **IDE** | VS Code + rust-analyzer | Rust 개발 표준 환경 |

### 2.1 핵심 크레이트(crate) 의존성

```toml
[dependencies]
native-windows-gui = "1.0"      # Win32 GUI
native-windows-derive = "1.0"   # nwg 매크로
minimp3 = "0.5"                 # MP3 디코딩 (minimp3 C 라이브러리 바인딩)
hound = "3.5"                   # WAV 읽기/쓰기
rubato = "0.16"                 # 샘플 레이트 변환

[build-dependencies]
winres = "0.1"                  # Windows 리소스 (아이콘 등) 임베딩
```

### 2.2 왜 ffmpeg를 쓰지 않는가

| | ffmpeg 프로세스 호출 | 순수 Rust 라이브러리 |
|---|---|---|
| 배포 | ffmpeg.exe 번들 필요 (~100MB+) 또는 사용자 설치 필요 | 단일 EXE (~2-4MB) |
| 시작 시간 | 프로세스 spawn 오버헤드 | 함수 호출. 오버헤드 없음 |
| 메모리 | ffmpeg 프로세스 별도 메모리 | 인프로세스. 스트리밍 처리로 최소 메모리 |
| 에러 처리 | stderr 파싱 필요 | Rust Result 타입으로 정밀 제어 |
| MP3→WAV 한정 | ffmpeg 전체를 들고 다닐 필요 없음 | 필요한 코덱만 포함 |

---

## 3. 지원할 오디오 옵션

### 3.1 샘플 레이트 (Sample Rate)

| GUI 표시 | 내부 값 | 처리 |
|-----------|---------|------|
| 원본 유지 | `None` | 리샘플링 생략 |
| 8,000 Hz | `8000` | `rubato`로 리샘플링 |
| 11,025 Hz | `11025` | `rubato`로 리샘플링 |
| 22,050 Hz | `22050` | `rubato`로 리샘플링 |
| 44,100 Hz (CD) | `44100` | `rubato`로 리샘플링 |
| 48,000 Hz (DVD) | `48000` | `rubato`로 리샘플링 |
| 96,000 Hz | `96000` | `rubato`로 리샘플링 |

### 3.2 비트 뎁스 (Bit Depth)

| GUI 표시 | `hound` 설정 |
|-----------|-------------|
| 16-bit PCM (기본) | `SampleFormat::Int`, `bits_per_sample: 16` |
| 24-bit PCM | `SampleFormat::Int`, `bits_per_sample: 24` |
| 32-bit PCM | `SampleFormat::Int`, `bits_per_sample: 32` |
| 32-bit Float | `SampleFormat::Float`, `bits_per_sample: 32` |

### 3.3 채널 (Channels)

| GUI 표시 | 처리 |
|-----------|------|
| 원본 유지 | 변환 없음 |
| Mono | 스테레오 → (L+R)/2 다운믹스 |
| Stereo | 모노 → 양쪽 동일 복제 |

### 3.4 볼륨 조절

| GUI 표시 | 처리 |
|-----------|------|
| 슬라이더 (0.1 ~ 3.0, 기본 1.0) | 각 샘플에 계수 곱셈. 클리핑 방지 포함 |

---

## 4. 프로젝트 폴더 구조

```
c:\dev\LeeWavConv\
├── plan.md                    # 이 설계문서
├── README.md
├── LICENSE
│
└── src/
    └── lee_wav_conv/          # Rust Cargo 프로젝트 루트
        ├── Cargo.toml         # 의존성 및 빌드 설정
        ├── build.rs           # 빌드 스크립트 (Windows 리소스 임베딩)
        │
        └── src/
            ├── main.rs        # 진입점. GUI 초기화 및 이벤트 루프
            ├── ui.rs          # nwg UI 정의 (윈도우, 컨트롤, 레이아웃)
            ├── converter.rs   # MP3→WAV 변환 핵심 로직
            ├── audio.rs       # 오디오 처리 (리샘플링, 채널 변환, 볼륨)
            └── models.rs      # 데이터 모델 (AudioOptions, ConversionItem)
```

---

## 5. 시스템 아키텍처

### 5.1 전체 구조

```
┌──────────────────────────────────────────────────────────┐
│                    main.rs (진입점)                       │
│  - nwg::init(), 고DPI 설정                               │
│  - App 생성 및 이벤트 루프 실행                            │
└────────────────────────┬─────────────────────────────────┘
                         │
                         ▼
┌──────────────────────────────────────────────────────────┐
│                    ui.rs (GUI 레이어)                     │
│                                                          │
│  App 구조체 (nwg::NativeUi)                               │
│  ┌─────────────┐ ┌──────────────┐ ┌──────────────────┐   │
│  │ 파일 리스트  │ │ 옵션 패널    │ │ 버튼/프로그레스  │   │
│  │ ListView    │ │ ComboBox x3  │ │ Button, Progress │   │
│  │ + DragDrop  │ │ TrackBar x1  │ │ StatusBar        │   │
│  └──────┬──────┘ └──────┬───────┘ └────────┬─────────┘   │
│         │               │                  │              │
│  이벤트 핸들러:                                           │
│  ├── on_file_drop()    → 파일 추가                        │
│  ├── on_convert_click() → 변환 시작 (백그라운드 스레드)     │
│  ├── on_cancel_click()  → 변환 취소                       │
│  └── on_remove_click()  → 선택 항목 삭제                   │
└────────────────────────┬─────────────────────────────────┘
                         │ std::thread::spawn
                         ▼
┌──────────────────────────────────────────────────────────┐
│              converter.rs (변환 엔진)                      │
│                                                          │
│  convert_file(input, output, options) -> Result<()>       │
│  ┌────────────────────────────────────────────────────┐   │
│  │ 1. MP3 디코딩  ─────────────────────────(minimp3)  │   │
│  │    파일 읽기 → Frame 단위 디코딩 → f32 PCM 샘플    │   │
│  │                                                    │   │
│  │ 2. 오디오 처리  ────────────────────────(audio.rs)  │   │
│  │    채널 변환 → 리샘플링 → 볼륨 조절 → 클리핑 방지  │   │
│  │                                                    │   │
│  │ 3. WAV 인코딩  ──────────────────────────(hound)   │   │
│  │    WavSpec 설정 → 샘플 쓰기 → 파일 완성            │   │
│  └────────────────────────────────────────────────────┘   │
└──────────────────────────────────────────────────────────┘
                         │
                         ▼
┌──────────────────────────────────────────────────────────┐
│                audio.rs (오디오 DSP)                       │
│                                                          │
│  - resample(samples, from_rate, to_rate) → Vec<f32>      │
│  - convert_channels(samples, from_ch, to_ch) → Vec<f32>  │
│  - apply_volume(samples, volume) → Vec<f32>              │
│  - clip_samples(samples) → Vec<f32>                      │
└──────────────────────────────────────────────────────────┘
```

### 5.2 데이터 모델

#### `AudioOptions` (models.rs)

```rust
pub struct AudioOptions {
    pub sample_rate: Option<u32>,    // None = 원본 유지
    pub bit_depth: BitDepth,         // 기본: I16
    pub channels: Option<u16>,       // None = 원본 유지
    pub volume: f32,                 // 기본: 1.0
}

pub enum BitDepth {
    I16,        // 16-bit signed int
    I24,        // 24-bit signed int
    I32,        // 32-bit signed int
    F32,        // 32-bit float
}
```

#### `ConversionItem` (models.rs)

```rust
pub struct ConversionItem {
    pub input_path: PathBuf,
    pub output_path: PathBuf,        // 자동 생성: .mp3 → .wav
    pub status: ConversionStatus,
    pub error_message: Option<String>,
}

pub enum ConversionStatus {
    Pending,
    Converting,
    Completed,
    Error,
}
```

### 5.3 변환 파이프라인 상세

```
MP3 파일 (디스크)
    │
    │  std::fs::File + BufReader
    ▼
┌─────────────────────────┐
│  minimp3::Decoder       │  프레임 단위로 MP3 디코딩
│  - 출력: Vec<i16>       │  프레임당 1152 샘플 (MPEG1) 또는 576 샘플
│  - 메타: sample_rate,   │
│          channels        │
└────────────┬────────────┘
             │  i16 → f32 정규화 (÷ 32768.0)
             ▼
┌─────────────────────────┐
│  채널 변환 (선택적)      │  stereo→mono: (L+R)*0.5
│                         │  mono→stereo: L=R=sample
└────────────┬────────────┘
             │
             ▼
┌─────────────────────────┐
│  리샘플링 (선택적)       │  rubato::SincFixedIn
│  from_rate → to_rate    │  고품질 sinc 보간
└────────────┬────────────┘
             │
             ▼
┌─────────────────────────┐
│  볼륨 조절 (선택적)      │  sample *= volume
│  + 클리핑 방지           │  clamp(-1.0, 1.0)
└────────────┬────────────┘
             │  f32 → 대상 비트뎁스 변환
             ▼
┌─────────────────────────┐
│  hound::WavWriter       │  WAV 헤더 + PCM 데이터 쓰기
│  - format: 설정된 비트뎁스│
│  - sample_rate: 최종 값  │
│  - channels: 최종 값     │
└────────────┬────────────┘
             │
             ▼
WAV 파일 (디스크)
```

### 5.4 스레딩 모델

```
┌──────────────────────┐     ┌──────────────────────────┐
│    메인 스레드        │     │   워커 스레드             │
│    (Win32 UI 루프)    │     │   (std::thread)          │
│                      │     │                          │
│  이벤트 처리          │     │  파일별 순차 변환:        │
│  UI 갱신              │◄────│  convert_file() 반복      │
│  nwg::dispatch_thread │     │                          │
│  _events()로 UI 업데이│     │  nwg::Notice로           │
│  트 수신              │     │  진행 상황 전달 ──────────►│
│                      │     │                          │
│  취소 플래그           │     │  AtomicBool 확인          │
│  (Arc<AtomicBool>)───►│     │  → true면 중단            │
└──────────────────────┘     └──────────────────────────┘
```

- **메인 스레드**: Win32 메시지 루프 전용. UI 절대 블록하지 않음.
- **워커 스레드**: 변환 작업 실행. `nwg::Notice`로 메인 스레드에 완료/진행 알림.
- **취소**: `Arc<AtomicBool>` 공유 플래그. 메인에서 set → 워커에서 파일 간 확인.

### 5.5 드래그 앤 드롭 흐름

```
사용자가 탐색기에서 .mp3 파일들을 끌어다 윈도우 위에 놓음
    │
    ▼
Win32 WM_DROPFILES 메시지 → nwg가 OnFileDrop 이벤트로 변환
    │
    ▼
이벤트 핸들러에서 파일 경로 리스트 수신
    │
    ▼
.mp3 확장자 필터링 (대소문자 무시)
    │
    ▼
ConversionItem 생성 (output_path = stem + ".wav")
중복 경로 확인 후 리스트에 추가
    │
    ▼
ListView에 행 추가 → UI 갱신
```

### 5.6 출력 파일명 규칙

| 입력 | 출력 |
|------|------|
| `C:\Music\song.mp3` | `C:\Music\song.wav` |
| `C:\Music\song.MP3` | `C:\Music\song.wav` |
| `C:\Music\my song (2).mp3` | `C:\Music\my song (2).wav` |

- 같은 디렉토리에 동일 stem의 `.wav` 파일 생성
- 이미 존재하면 덮어쓰기 (기본 동작)

---

## 6. UI 레이아웃 설계

Win32 네이티브 컨트롤만 사용. 클래식 윈도우 스타일.

```
┌──────────────────────────────────────────────────────┐
│  LeeWavConv                                   [─][□][×] │
├──────────────────────────────────────────────────────┤
│                                                      │
│  Sample Rate: [원본 유지        ▼]  Bit Depth: [16-bit PCM  ▼] │
│  Channels:    [원본 유지        ▼]  Volume:    [====●=====] 1.0 │
│                                                      │
│  ┌────────────────────────────────────────────────┐  │
│  │ 파일명              │ 상태     │ 출력          │  │
│  ├─────────────────────┼──────────┼───────────────┤  │
│  │ song1.mp3           │ 대기     │ song1.wav     │  │
│  │ song2.mp3           │ 완료     │ song2.wav     │  │
│  │ song3.mp3           │ 오류     │ song3.wav     │  │
│  │                     │          │               │  │
│  │     MP3 파일을 여기에 드래그하세요              │  │
│  │                     │          │               │  │
│  └────────────────────────────────────────────────┘  │
│                                                      │
│  [파일 추가]  [선택 삭제]  [전체 삭제]               │
│                                                      │
│  [████████████████░░░░░░░░░░░░]  3 / 5              │
│                                                      │
│              [변환 시작]    [취소]                    │
│                                                      │
├──────────────────────────────────────────────────────┤
│  준비됨                                              │
└──────────────────────────────────────────────────────┘
```

### 6.1 컨트롤 매핑

| UI 요소 | nwg 위젯 | 용도 |
|---------|----------|------|
| 윈도우 | `nwg::Window` | DragDrop 활성화 |
| 샘플 레이트 | `nwg::ComboBox` | 드롭다운 선택 |
| 비트 뎁스 | `nwg::ComboBox` | 드롭다운 선택 |
| 채널 | `nwg::ComboBox` | 드롭다운 선택 |
| 볼륨 | `nwg::TrackBar` | 슬라이더 (10~300, /100 = 0.1~3.0) |
| 볼륨 값 표시 | `nwg::Label` | 현재 볼륨 숫자 |
| 파일 목록 | `nwg::ListView` | 3열: 파일명, 상태, 출력 |
| 파일 추가 | `nwg::Button` | `nwg::FileDialog` 호출 |
| 선택 삭제 | `nwg::Button` | 선택된 항목 삭제 |
| 전체 삭제 | `nwg::Button` | 목록 초기화 |
| 진행 바 | `nwg::ProgressBar` | 전체 진행률 |
| 진행 텍스트 | `nwg::Label` | "3 / 5" |
| 변환 시작 | `nwg::Button` | 변환 트리거 |
| 취소 | `nwg::Button` | 변환 중단 |
| 상태 바 | `nwg::StatusBar` | 상태 메시지 |

---

## 7. 개발 환경 구성 및 실행 방법

### 7.1 사전 요구사항

| 도구 | 용도 | 설치 방법 |
|------|------|-----------|
| Rust toolchain (stable) | 컴파일러 + Cargo | `rustup` 설치 |
| VS Code | 에디터 | 이미 사용 중 |
| rust-analyzer 확장 | 코드 분석, 자동완성 | VS Code 마켓플레이스 |
| MSVC Build Tools | Windows 링커 | Visual Studio Build Tools 또는 rustup이 자동 설정 |

### 7.2 Rust 설치

```powershell
# rustup 설치 (이미 있다면 생략)
winget install Rustlang.Rustup

# stable 툴체인 확인
rustup default stable
rustup update
```

### 7.3 프로젝트 생성

```powershell
cd c:\dev\LeeWavConv
cargo init src/lee_wav_conv --name lee_wav_conv
```

### 7.4 개발 중 실행

```powershell
cd c:\dev\LeeWavConv\src\lee_wav_conv
cargo run
```

- 첫 빌드: 크레이트 다운로드 + 컴파일 (수 분 소요)
- 이후: 증분 빌드 (수 초)

### 7.5 디버그 (VS Code)

`.vscode/launch.json` 설정 후 F5로 디버그 실행 가능.
CodeLLDB 또는 MSVC 디버거 확장 사용.

---

## 8. 빌드 및 배포

### 8.1 Debug 빌드 (개발용)

```powershell
cargo build
```

출력: `target\debug\lee_wav_conv.exe` (디버그 심볼 포함, 크기 큼)

### 8.2 Release 빌드 (배포용)

```powershell
cargo build --release
```

출력: `target\release\lee_wav_conv.exe`

- LTO, 최적화 적용
- **예상 크기: 2~4MB** (모든 것 내장, 단일 EXE)
- .NET 런타임, ffmpeg 등 외부 의존성 전혀 없음

### 8.3 Cargo.toml 릴리스 최적화 설정

```toml
[profile.release]
opt-level = 3          # 최대 최적화
lto = true             # Link-Time Optimization (바이너리 크기 축소 + 성능 향상)
codegen-units = 1      # 단일 코드제너 유닛 (더 나은 최적화, 빌드 시간 증가)
panic = "abort"        # panic 시 abort (unwind 코드 제거로 크기 축소)
strip = true           # 디버그 심볼 제거
```

### 8.4 배포

`target\release\lee_wav_conv.exe` **하나만 복사하면 끝**.

- 별도 설치 과정 없음
- .NET, Java, Python 등 런타임 불필요
- ffmpeg 불필요
- DLL 불필요 (Win32 API는 Windows에 포함)

---

## 9. 에러 처리 전략

| 상황 | 처리 |
|------|------|
| MP3 파일 손상 / 디코딩 실패 | minimp3 에러 → 해당 파일 상태를 "오류"로 표시, 에러 메시지 포함, 나머지 계속 |
| 입력 파일 없음 (이동/삭제됨) | `std::io::Error` 처리 → 오류 표시, 건너뜀 |
| 출력 경로 쓰기 권한 없음 | 에러 표시, 해당 파일 건너뜀 |
| 출력 파일 이미 존재 | 기본적으로 덮어쓰기 |
| 디스크 공간 부족 | hound 쓰기 에러 → 오류 표시 |
| 변환 중 취소 | `AtomicBool` 플래그 → 현재 파일 완료 후 중지, 미완성 파일 삭제 |
| 빈 MP3 파일 | 디코딩 결과 0 샘플 → 경고 표시 |

---

## 10. 성능 비교 (예상)

| | C# WPF + ffmpeg 프로세스 | Rust 네이티브 |
|---|---|---|
| 시작 시간 | ~1-2초 (.NET 런타임 로드) | ~50ms (네이티브) |
| 파일당 변환 | ~200ms + 프로세스 spawn 오버헤드 | ~50-100ms (인프로세스) |
| 메모리 | ~80-120MB (.NET + ffmpeg) | ~5-15MB |
| 배포 크기 | 60-80MB (self-contained) | 2-4MB |
| 외부 의존성 | .NET 런타임 또는 ffmpeg | 없음 |

---

## 11. 향후 확장 가능성 (현재 범위 외)

> 아래 항목들은 현재 구현 범위에 포함되지 않으나, 구조적으로 확장 가능하게 설계한다.

- WAV 외 다른 출력 포맷 지원 (FLAC: `symphonia` 추가)
- MP3 외 다른 입력 포맷 지원 (OGG, FLAC 등)
- 출력 디렉토리 지정 옵션
- 병렬 변환 (rayon 크레이트)
- 설정 파일 저장/로드
- 배치 모드 (CLI 인자로 변환)
