use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use native_windows_derive as nwd;
use native_windows_gui as nwg;

use crate::converter;
use crate::models::*;

// ── Win32 FFI: shell icon + status bar height + min-size ──────────────────────

/// Windows SHFILEINFOW layout (comm/shellapi.h)
#[repr(C)]
struct ShFileInfoW {
    h_icon: *mut std::ffi::c_void,  // HICON
    i_icon: i32,
    dw_attributes: u32,
    sz_display_name: [u16; 260],
    sz_type_name: [u16; 80],
}

/// POINT / MINMAXINFO for WM_GETMINMAXINFO
#[repr(C)]
struct WinPoint { x: i32, y: i32 }

#[repr(C)]
struct MinMaxInfo {
    reserved:       WinPoint,   // ptReserved
    max_size:       WinPoint,   // ptMaxSize
    max_position:   WinPoint,   // ptMaxPosition
    min_track_size: WinPoint,   // ptMinTrackSize  ← we set this
    max_track_size: WinPoint,   // ptMaxTrackSize
}

unsafe extern "system" {
    fn SendMessageW(
        hwnd: *mut std::ffi::c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    fn SHGetFileInfoW(
        psz_path: *const u16,
        dw_file_attributes: u32,
        psfi: *mut ShFileInfoW,
        cb_file_info: u32,
        u_flags: u32,
    ) -> usize;
}

#[derive(Default, nwd::NwgUi)]
pub struct App {
    #[nwg_control(
        size: (720, 560),
        position: (200, 100),
        title: concat!("LeeWavConv v", env!("CARGO_PKG_VERSION"), " — MP3 to WAV"),
        flags: "WINDOW|VISIBLE|RESIZABLE",
        accept_files: true
    )]
    #[nwg_events(
        OnWindowClose: [App::on_close],
        OnFileDrop: [App::on_file_drop(SELF, EVT_DATA)]
    )]
    pub window: nwg::Window,

    #[nwg_layout(parent: window, spacing: 2, max_row: Some(14), max_column: Some(6))]
    grid: nwg::GridLayout,

    // ── Row 0: Sample Rate & Encoding ──
    #[nwg_control(text: "Sample Rate:")]
    #[nwg_layout_item(layout: grid, row: 0, col: 0)]
    lbl_sample_rate: nwg::Label,

    #[nwg_control(
        collection: vec![
            "원본 유지", "8,000 Hz", "11,025 Hz", "22,050 Hz",
            "44,100 Hz (CD)", "48,000 Hz (DVD)", "96,000 Hz"
        ],
        selected_index: Some(1)
    )]
    #[nwg_layout_item(layout: grid, row: 0, col: 1, col_span: 2)]
    combo_sample_rate: nwg::ComboBox<&'static str>,

    #[nwg_control(text: "인코딩:")]
    #[nwg_layout_item(layout: grid, row: 0, col: 3)]
    lbl_encoding: nwg::Label,

    #[nwg_control(
        collection: vec!["PCM (비압축)", "IEEE Float"],
        selected_index: Some(0)
    )]
    #[nwg_layout_item(layout: grid, row: 0, col: 4, col_span: 2)]
    combo_encoding: nwg::ComboBox<&'static str>,

    // ── Row 1: Channels & Sample Bits ──
    #[nwg_control(text: "Channels:")]
    #[nwg_layout_item(layout: grid, row: 1, col: 0)]
    lbl_channels: nwg::Label,

    #[nwg_control(
        collection: vec!["원본 유지", "Mono", "Stereo"],
        selected_index: Some(1)
    )]
    #[nwg_layout_item(layout: grid, row: 1, col: 1, col_span: 2)]
    combo_channels: nwg::ComboBox<&'static str>,

    #[nwg_control(text: "샘플 크기:")]
    #[nwg_layout_item(layout: grid, row: 1, col: 3)]
    lbl_sample_bits: nwg::Label,

    #[nwg_control(
        collection: vec!["16비트 정수", "24비트 정수", "32비트 정수"],
        selected_index: Some(0)
    )]
    #[nwg_layout_item(layout: grid, row: 1, col: 4, col_span: 2)]
    combo_sample_bits: nwg::ComboBox<&'static str>,

    // ── Row 2: Volume + 쉐이프드 디더링 ──
    #[nwg_control(text: "Volume:")]
    #[nwg_layout_item(layout: grid, row: 2, col: 0)]
    lbl_volume: nwg::Label,

    #[nwg_control(range: Some(10..300), pos: Some(100), focus: false)]
    #[nwg_layout_item(layout: grid, row: 2, col: 1, col_span: 2)]
    #[nwg_events(OnHorizontalScroll: [App::on_volume_change])]
    volume_slider: nwg::TrackBar,

    #[nwg_control(text: "1.0")]
    #[nwg_layout_item(layout: grid, row: 2, col: 3)]
    lbl_volume_val: nwg::Label,

    #[nwg_control(text: "쉐이프드 디더링", check_state: nwg::CheckBoxState::Checked)]
    #[nwg_layout_item(layout: grid, row: 2, col: 4, col_span: 2)]
    chk_dither: nwg::CheckBox,

    // ── Row 3-9: File List ──
    #[nwg_control(
        list_style: nwg::ListViewStyle::Detailed,
        ex_flags: nwg::ListViewExFlags::FULL_ROW_SELECT | nwg::ListViewExFlags::GRID
    )]
    #[nwg_layout_item(layout: grid, row: 3, col: 0, col_span: 6, row_span: 7)]
    file_list: nwg::ListView,

    // ── Row 10: File buttons ──
    #[nwg_control(text: "파일 추가")]
    #[nwg_layout_item(layout: grid, row: 10, col: 0, col_span: 2)]
    #[nwg_events(OnButtonClick: [App::on_add_files])]
    btn_add: nwg::Button,

    #[nwg_control(text: "선택 삭제")]
    #[nwg_layout_item(layout: grid, row: 10, col: 2, col_span: 2)]
    #[nwg_events(OnButtonClick: [App::on_remove_selected])]
    btn_remove: nwg::Button,

    #[nwg_control(text: "전체 삭제")]
    #[nwg_layout_item(layout: grid, row: 10, col: 4, col_span: 2)]
    #[nwg_events(OnButtonClick: [App::on_clear_all])]
    btn_clear: nwg::Button,

    // ── Row 11: Progress ──
    #[nwg_control(range: 0..100, pos: 0)]
    #[nwg_layout_item(layout: grid, row: 11, col: 0, col_span: 4)]
    progress_bar: nwg::ProgressBar,

    #[nwg_control(text: "0 / 0")]
    #[nwg_layout_item(layout: grid, row: 11, col: 4, col_span: 2)]
    lbl_progress: nwg::Label,

    // ── Row 12: Convert/Cancel ──
    #[nwg_control(text: "변환 시작")]
    #[nwg_layout_item(layout: grid, row: 12, col: 1, col_span: 2)]
    #[nwg_events(OnButtonClick: [App::on_convert])]
    btn_convert: nwg::Button,

    #[nwg_control(text: "취소", enabled: false)]
    #[nwg_layout_item(layout: grid, row: 12, col: 3, col_span: 2)]
    #[nwg_events(OnButtonClick: [App::on_cancel])]
    btn_cancel: nwg::Button,

    // ── Row 13: Status bar ──
    #[nwg_control(parent: window, text: "준비됨")]
    status_bar: nwg::StatusBar,

    // ── File dialog ──
    #[nwg_resource(
        title: "MP3 파일 선택",
        action: nwg::FileDialogAction::Open,
        multiselect: true,
        filters: "MP3(*.mp3)"
    )]
    file_dialog: nwg::FileDialog,

    // ── Worker notice ──
    #[nwg_control]
    #[nwg_events(OnNotice: [App::on_worker_update])]
    worker_notice: nwg::Notice,

    // ── Internal state (not nwg controls) ──
    files: RefCell<Vec<ConversionItem>>,
    is_converting: Cell<bool>,
    cancel_flag: RefCell<Option<Arc<AtomicBool>>>,
    status_updates: RefCell<Option<Arc<Mutex<Vec<StatusUpdate>>>>>,
    /// Keeps the WM_GETMINMAXINFO raw handler alive for the window lifetime.
    min_size_handler: RefCell<Option<nwg::RawEventHandler>>,
}

impl App {
    /// Initialize ListView columns. Call after build_ui.
    pub fn init_list_view(&self) {
        self.file_list.insert_column(nwg::InsertListViewColumn {
            index: Some(0),
            fmt: None,
            width: Some(280),
            text: Some("파일명".to_string()),
        });
        self.file_list.insert_column(nwg::InsertListViewColumn {
            index: Some(1),
            fmt: None,
            width: Some(80),
            text: Some("상태".to_string()),
        });
        self.file_list.insert_column(nwg::InsertListViewColumn {
            index: Some(2),
            fmt: None,
            width: Some(280),
            text: Some("출력 파일".to_string()),
        });
        self.file_list.set_headers_enabled(true);
    }

    /// Win32-level initialization: status bar height, window icon, minimum size.
    /// Call once after build_ui() and init_list_view().
    pub fn init_win32(&self) {
        // Win32 constants (avoids extra crate dependency)
        const SB_SETMINHEIGHT: u32 = 0x0408; // WM_USER + 8
        const WM_SIZE:         u32 = 0x0005;
        const WM_SETICON:      u32 = 0x0080;
        const SHGFI_ICON:              u32 = 0x100;
        const SHGFI_USEFILEATTRIBUTES: u32 = 0x010;
        const SHGFI_LARGEICON:         u32 = 0x000;
        const SHGFI_SMALLICON:         u32 = 0x001;
        const FILE_ATTRIBUTE_NORMAL:   u32 = 0x080;

        unsafe {
            let hwnd    = self.window.handle.hwnd().unwrap()      as *mut std::ffi::c_void;
            let sb_hwnd = self.status_bar.handle.hwnd().unwrap()  as *mut std::ffi::c_void;

            // 1. 상태바 최소 높이 확장 (한글 글자 아래 잘림 방지)
            SendMessageW(sb_hwnd, SB_SETMINHEIGHT, 28, 0);
            SendMessageW(sb_hwnd, WM_SIZE, 0, 0);

            // 2. .wav 파일 형식 아이콘을 Windows 셸에서 가져와 창에 적용
            //    (실제 파일 없이 확장자 속성만 사용 → SHGFI_USEFILEATTRIBUTES)
            let wav_path: [u16; 5] = [b'.' as u16, b'w' as u16, b'a' as u16, b'v' as u16, 0];
            let fi_size = std::mem::size_of::<ShFileInfoW>() as u32;

            let mut fi_large: ShFileInfoW = std::mem::zeroed();
            SHGetFileInfoW(
                wav_path.as_ptr(), FILE_ATTRIBUTE_NORMAL,
                &mut fi_large, fi_size,
                SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | SHGFI_LARGEICON,
            );
            if !fi_large.h_icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, 1, fi_large.h_icon as isize); // ICON_BIG=1
            }

            let mut fi_small: ShFileInfoW = std::mem::zeroed();
            SHGetFileInfoW(
                wav_path.as_ptr(), FILE_ATTRIBUTE_NORMAL,
                &mut fi_small, fi_size,
                SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | SHGFI_SMALLICON,
            );
            if !fi_small.h_icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, 0, fi_small.h_icon as isize); // ICON_SMALL=0
            }
        }

        // 3. WM_GETMINMAXINFO 핸들러로 최소 창 크기 고정 (초기 720×560)
        let handler = nwg::bind_raw_event_handler(
            &self.window.handle,
            0x1_0001,
            |_, msg, _, lparam| {
                if msg == 0x0024u32 { // WM_GETMINMAXINFO
                    unsafe {
                        let info = &mut *(lparam as *mut MinMaxInfo);
                        info.min_track_size.x = 720;
                        info.min_track_size.y = 560;
                    }
                    return Some(0isize);
                }
                None
            },
        );
        *self.min_size_handler.borrow_mut() = handler.ok();
    }

    // ── Event Handlers ──

    fn on_close(&self) {
        // Signal cancel if converting
        if let Some(flag) = self.cancel_flag.borrow().as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
        nwg::stop_thread_dispatch();
    }

    fn on_file_drop(&self, data: &nwg::EventData) {
        if self.is_converting.get() {
            return;
        }
        if let nwg::EventData::OnFileDrop(drop) = data {
            let files = drop.files();
            let mut added = 0;
            for file_path in files {
                let path = PathBuf::from(&file_path);
                if let Some(ext) = path.extension() {
                    if ext.to_ascii_lowercase() == "mp3" {
                        self.add_file(path);
                        added += 1;
                    }
                }
            }
            if added > 0 {
                self.status_bar
                    .set_text(0, &format!("{} 파일 추가됨", added));
            }
        }
    }

    fn on_add_files(&self) {
        if self.is_converting.get() {
            return;
        }
        if self.file_dialog.run(Some(&self.window)) {
            if let Ok(selected) = self.file_dialog.get_selected_items() {
                let mut added = 0;
                for item in selected {
                    let path = PathBuf::from(item);
                    if let Some(ext) = path.extension() {
                        if ext.to_ascii_lowercase() == "mp3" {
                            self.add_file(path);
                            added += 1;
                        }
                    }
                }
                if added > 0 {
                    self.status_bar
                        .set_text(0, &format!("{} 파일 추가됨", added));
                }
            }
        }
    }

    fn on_remove_selected(&self) {
        if self.is_converting.get() {
            return;
        }
        // Get selected indices (in reverse order to avoid index shifting)
        let mut selected: Vec<usize> = Vec::new();
        let count = self.file_list.len();
        for i in 0..count {
            if self.file_list.item(i, 0, 256).map_or(false, |item| item.selected) {
                selected.push(i);
            }
        }

        selected.sort_unstable_by(|a, b| b.cmp(a)); // reverse sort

        // Data model 수정: borrow_mut을 명시적으로 drop한 뒤 UI 조작
        {
            let mut files = self.files.borrow_mut();
            remove_items_at(&mut files, &selected);
        } // ← borrow_mut 여기서 해제

        // ListView UI 갱신은 borrow 해제 후 수행 (Win32 메시지 재진입 안전)
        for &idx in &selected {
            self.file_list.remove_item(idx);
        }

        self.update_progress_label();
    }

    fn on_clear_all(&self) {
        if self.is_converting.get() {
            return;
        }
        self.files.borrow_mut().clear();
        // Remove all items from ListView
        while self.file_list.len() > 0 {
            self.file_list.remove_item(0);
        }
        self.progress_bar.set_pos(0);
        self.lbl_progress.set_text("0 / 0");
        self.status_bar.set_text(0, "목록이 초기화되었습니다");
    }

    fn on_volume_change(&self) {
        let pos = self.volume_slider.pos();
        let volume = pos as f32 / 100.0;
        self.lbl_volume_val.set_text(&format!("{:.1}", volume));
    }

    fn on_convert(&self) {
        if self.is_converting.get() {
            return;
        }

        let pending_count = {
            let files = self.files.borrow();
            files
                .iter()
                .filter(|f| f.status == ConversionStatus::Pending)
                .count()
        }; // ← borrow 해제 후 modal 다이얼로그 호출

        if pending_count == 0 {
            nwg::modal_info_message(&self.window, "알림", "변환할 파일이 없습니다.");
            return;
        }

        // Build options from UI
        let options = self.build_options();

        // Prepare shared state
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let updates: Arc<Mutex<Vec<StatusUpdate>>> = Arc::new(Mutex::new(Vec::new()));

        *self.cancel_flag.borrow_mut() = Some(cancel_flag.clone());
        *self.status_updates.borrow_mut() = Some(updates.clone());

        // Collect items to convert
        let items: Vec<(usize, PathBuf, PathBuf)> = {
            let files = self.files.borrow();
            files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.status == ConversionStatus::Pending)
                .map(|(i, f)| (i, f.input_path.clone(), f.output_path.clone()))
                .collect()
        };

        // Update UI state
        self.is_converting.set(true);
        self.btn_convert.set_enabled(false);
        self.btn_add.set_enabled(false);
        self.btn_remove.set_enabled(false);
        self.btn_clear.set_enabled(false);
        self.btn_cancel.set_enabled(true);
        self.progress_bar.set_range(0..items.len() as u32);
        self.progress_bar.set_pos(0);
        self.status_bar.set_text(0, "변환 중...");

        let sender = self.worker_notice.sender();

        // Spawn worker thread
        std::thread::spawn(move || {
            for (idx, input, output) in &items {
                // Check cancel
                if cancel_flag.load(Ordering::SeqCst) {
                    break;
                }

                // Mark as converting
                if let Ok(mut q) = updates.lock() {
                    q.push(StatusUpdate {
                        index: *idx,
                        status: ConversionStatus::Converting,
                        error_message: None,
                    });
                }
                sender.notice();

                // Convert
                let result = converter::convert_file(input, output, &options);

                let (status, err_msg) = match result {
                    Ok(()) => (ConversionStatus::Completed, None),
                    Err(e) => {
                        // Clean up partial output file on error
                        let _ = std::fs::remove_file(output);
                        (ConversionStatus::Error, Some(e.to_string()))
                    }
                };

                if let Ok(mut q) = updates.lock() {
                    q.push(StatusUpdate {
                        index: *idx,
                        status,
                        error_message: err_msg,
                    });
                }
                sender.notice();
            }

            // Final signal: conversion complete
            // We use a special update with index usize::MAX to signal completion
            if let Ok(mut q) = updates.lock() {
                q.push(StatusUpdate {
                    index: usize::MAX,
                    status: ConversionStatus::Completed,
                    error_message: None,
                });
            }
            sender.notice();
        });
    }

    fn on_cancel(&self) {
        if let Some(flag) = self.cancel_flag.borrow().as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
        self.status_bar.set_text(0, "취소 요청됨...");
    }

    fn on_worker_update(&self) {
        let updates_arc = self.status_updates.borrow();
        let Some(updates_ref) = updates_arc.as_ref() else {
            return;
        };

        let pending: Vec<StatusUpdate> = {
            let mut q = updates_ref.lock().unwrap();
            q.drain(..).collect()
        };

        let mut files = self.files.borrow_mut();
        let mut finished = false;

        for update in pending {
            if update.index == usize::MAX {
                // Conversion complete signal
                finished = true;
                continue;
            }

            if update.index < files.len() {
                files[update.index].status = update.status;
                files[update.index].error_message = update.error_message.clone();

                // Update ListView row
                self.update_list_row(update.index, &files[update.index]);
            }
        }

        // Update progress
        let completed = files
            .iter()
            .filter(|f| {
                f.status == ConversionStatus::Completed || f.status == ConversionStatus::Error
            })
            .count();
        drop(files);

        self.progress_bar.set_pos(completed as u32);
        self.lbl_progress
            .set_text(&format!("{} / {}", completed, self.progress_bar.range().end));

        if finished {
            self.is_converting.set(false);
            self.btn_convert.set_enabled(true);
            self.btn_add.set_enabled(true);
            self.btn_remove.set_enabled(true);
            self.btn_clear.set_enabled(true);
            self.btn_cancel.set_enabled(false);
            *self.cancel_flag.borrow_mut() = None;

            let files = self.files.borrow();
            let success = files
                .iter()
                .filter(|f| f.status == ConversionStatus::Completed)
                .count();
            let errors = files
                .iter()
                .filter(|f| f.status == ConversionStatus::Error)
                .count();

            if errors > 0 {
                self.status_bar
                    .set_text(0, &format!("완료: {} 성공, {} 오류", success, errors));
            } else {
                self.status_bar
                    .set_text(0, &format!("변환 완료: {} 파일", success));
            }
        }
    }

    // ── Helper methods ──

    fn add_file(&self, path: PathBuf) {
        // Check for duplicates
        {
            let files = self.files.borrow();
            if files.iter().any(|f| f.input_path == path) {
                return;
            }
        }

        let item = ConversionItem::new(path);
        let row = self.files.borrow().len();

        // Add to ListView
        self.file_list.insert_item(nwg::InsertListViewItem {
            index: Some(row as i32),
            column_index: 0,
            text: Some(item.file_name()),
            image: None,
        });
        self.file_list.insert_item(nwg::InsertListViewItem {
            index: Some(row as i32),
            column_index: 1,
            text: Some(item.status.label().to_string()),
            image: None,
        });
        self.file_list.insert_item(nwg::InsertListViewItem {
            index: Some(row as i32),
            column_index: 2,
            text: Some(item.output_file_name()),
            image: None,
        });

        self.files.borrow_mut().push(item);
        self.update_progress_label();
    }

    fn update_list_row(&self, row: usize, item: &ConversionItem) {
        // Update the status column
        self.file_list.insert_item(nwg::InsertListViewItem {
            index: Some(row as i32),
            column_index: 1,
            text: Some(item.status.label().to_string()),
            image: None,
        });
    }

    fn update_progress_label(&self) {
        let files = self.files.borrow();
        let completed = files
            .iter()
            .filter(|f| {
                f.status == ConversionStatus::Completed || f.status == ConversionStatus::Error
            })
            .count();
        let total = files.len();
        self.lbl_progress
            .set_text(&format!("{} / {}", completed, total));
    }

    fn build_options(&self) -> AudioOptions {
        let sr_index  = self.combo_sample_rate.selection().unwrap_or(0);
        let enc_index = self.combo_encoding.selection().unwrap_or(0);
        let sb_index  = self.combo_sample_bits.selection().unwrap_or(0);
        let ch_index  = self.combo_channels.selection().unwrap_or(0);
        let volume    = self.volume_slider.pos() as f32 / 100.0;
        let dither    = self.chk_dither.check_state() == nwg::CheckBoxState::Checked;

        AudioOptions {
            sample_rate: SAMPLE_RATES
                .get(sr_index)
                .and_then(|(_, rate)| *rate),
            encoding: Encoding::from_index(enc_index),
            sample_bits: SampleBits::from_index(sb_index),
            channels: CHANNEL_OPTIONS
                .get(ch_index)
                .and_then(|(_, ch)| *ch),
            volume,
            dither,
        }
    }
}
