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

    reset "기본값으로" "Reset";
    unset "없음" "None";
    press_keys "키를 누르세요" "Press keys";
    recording_help "Esc 취소, Backspace 해제" "Esc cancels, Backspace turns it off";
    needs_modifier "Ctrl이나 Alt와 함께 눌러 주세요." "Hold Ctrl or Alt as well.";
    taken_from "‘{}’에서 가져온 단축키입니다." "Taken from “{}”.";

    drop_import "놓으면 테마로 적용됩니다" "Drop to use as a theme";
    drop_paste "놓으면 경로를 붙여넣습니다" "Drop to paste the path";
}

pub fn strings(korean: bool) -> &'static Strings {
    if korean { &KOREAN } else { &ENGLISH }
}
