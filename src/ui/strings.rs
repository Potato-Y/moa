//! Every text people see. Labels are nouns, sentences are polite. `{}` stands for a name.

macro_rules! strings {
    ($($name:ident $korean:literal $english:literal;)*) => {
        pub struct Strings {
            $(pub $name: &'static str),*
        }

        static KOREAN: Strings = Strings { $($name: $korean),* };
        static ENGLISH: Strings = Strings { $($name: $english),* };
    };
}

strings! {
    menu "메뉴" "Menu";
    close "닫기" "Close";
    back "뒤로" "Back";
    escape "Esc" "Esc";
    delete "Delete" "Delete";

    theme "테마" "Theme";
    look "모양" "Look";
    terminal "터미널" "Terminal";
    shortcuts "단축키" "Shortcuts";

    type_to_search "이름을 입력해 검색" "Type to search";
    clear_search "검색어 지우기" "Clear search";
    no_theme "일치하는 테마가 없습니다." "No themes match.";
    remove "제거" "Remove";
    import_themes "테마 가져오기…" "Import themes…";
    theme_site "iterm2colorschemes.com" "iterm2colorschemes.com";
    drop_themes "{} 파일을 창에 놓아도 됩니다." "You can also drop files from {} on the window.";

    font "글꼴" "Font";
    default_font "기본 글꼴" "Default";
    font_size "글자 크기" "Text size";
    line_height "줄 간격" "Line height";
    padding "여백" "Padding";
    opacity "불투명도" "Opacity";
    cursor "커서" "Cursor";
    cursor_block "블록" "Block";
    cursor_hollow "빈 블록" "Outline";
    cursor_bar "세로줄" "Bar";
    cursor_underline "밑줄" "Underline";
    cursor_blink "커서 깜박임" "Blinking cursor";

    shell "셸" "Shell";
    default_shell "자동" "Automatic";
    start_folder "시작 폴더" "Start folder";
    home_folder "홈 폴더" "Home folder";
    use_home_folder "홈 폴더로 되돌리기" "Use the home folder";
    scrollback "스크롤백 줄 수" "Scrollback lines";
    bell "벨" "Bell";
    bell_off "끔" "Off";
    bell_visual "화면" "Flash";
    bell_sound "소리" "Sound";
    copy_on_select "선택하면 바로 복사" "Copy on select";
    right_click "오른쪽 클릭" "Right click";
    right_click_menu "메뉴" "Menu";
    right_click_paste "붙여넣기" "Paste";
    confirm_paste "여러 줄 붙여넣기 전에 확인" "Ask before pasting several lines";
    restore_window "창 크기와 위치 기억" "Remember window size and position";
    confirm_close "실행 중인 작업이 있으면 닫기 전에 확인" "Ask before closing while something runs";
    check_updates "새 버전 자동 확인" "Check for new versions";

    about "moa 정보" "About moa";
    version "버전 {}" "Version {}";
    look_for_update "업데이트 확인" "Check for updates";
    looking "확인하는 중…" "Checking…";
    up_to_date "최신 버전입니다." "moa is up to date.";
    look_failed "새 버전을 확인하지 못했습니다. 인터넷 연결을 확인한 뒤 다시 시도해 주세요." "Could not check for a new version. Check the internet connection and try again.";
    copy_version "버전 정보 복사" "Copy version";
    repository "GitHub" "GitHub";
    repository_name "Potato-Y/moa" "Potato-Y/moa";
    licenses "오픈 소스 라이선스" "Open source licenses";
    copyright "© 2026 Potato-Y. MIT 라이선스로 제공됩니다." "© 2026 Potato-Y. Available under the MIT License.";

    reset "기본값으로" "Reset";
    reset_page "기본값으로 되돌리기" "Restore defaults";
    unset "없음" "None";
    press_keys "키를 누르세요" "Press keys";
    recording_help "Esc 취소, Backspace 해제" "Esc cancels, Backspace turns it off";
    needs_modifier "Ctrl이나 Alt와 함께 눌러 주세요." "Hold Ctrl or Alt as well.";
    taken_from "‘{}’에서 가져온 단축키입니다." "Taken from “{}”.";

    drop_import "놓으면 테마로 적용됩니다" "Drop to use as a theme";
    drop_paste "놓으면 경로를 붙여넣습니다" "Drop to paste the path";

    settings_menu "설정…" "Settings…";
    themes_file_dialog "가져올 테마 파일 선택" "Choose theme files to import";
    folder_dialog "시작 폴더 선택" "Choose the start folder";
    cancel "취소" "Cancel";
    ask_paste "여러 줄을 붙여넣을까요?" "Paste several lines?";
    ask_paste_detail "붙여넣은 줄이 바로 실행될 수 있습니다." "The program may run them right away.";
    ask_close_tab "탭을 닫을까요?" "Close this tab?";
    ask_close_window "창을 닫을까요?" "Close this window?";
    ask_close_detail "실행 중인 프로그램이 종료됩니다." "Programs still running in it will end.";

    theme_applied "‘{}’ 테마를 적용했습니다." "Applied the theme “{}”.";
    page_reset "‘{}’ 설정을 기본값으로 바꿨습니다." "Restored the defaults for “{}”.";
    undo "되돌리기" "Undo";
    exited "프로그램이 코드 {}(으)로 끝났습니다. Enter로 다시 시작할 수 있습니다." "The program ended with code {}. Press Enter to restart it.";
    restart "다시 시작" "Restart";
    shell_failed "{}을(를) 시작하지 못해 기본 셸을 열었습니다." "Could not start {}, so the default shell opened.";
    console_missing "moa.exe 옆에 conpty.dll이나 OpenConsole.exe가 없어 입력이 일부 사라질 수 있습니다." "conpty.dll or OpenConsole.exe is missing next to moa.exe, so some input may be lost.";
    update_ready "moa {} 버전이 나왔습니다. 설치 파일을 다운로드해 실행하면 업데이트됩니다." "moa {} is available. Download and run the setup file to update.";
    open_download "다운로드 페이지 열기" "Open download page";
    later "나중에" "Later";
    save_failed "설정을 저장하지 못했습니다. {}" "Could not save the settings. {}";
    remove_failed "테마를 제거하지 못했습니다. {}" "Could not remove the theme. {}";
    version_copied "버전 정보를 복사했습니다." "Copied the version.";
    open_failed "{}을(를) 열지 못했습니다." "Could not open {}.";
    clipboard_failed "다른 프로그램이 클립보드를 쓰고 있습니다." "Another program is using the clipboard.";
    unknown_argument "알 수 없는 인수입니다. {}" "Unknown argument: {}";
    missing_value "{} 뒤에 폴더가 필요합니다." "{} needs a folder.";
    start_failed "moa를 시작하지 못했습니다." "moa could not start.";
    crashed "moa에 문제가 생겨 닫힙니다." "moa ran into a problem and has to close.";
}

pub fn strings(korean: bool) -> &'static Strings {
    if korean { &KOREAN } else { &ENGLISH }
}
