use super::*;

fn at(text: &str, cursor: usize, multiline: bool) -> TextEdit {
    TextEdit {
        cursor,
        ..TextEdit::new(multiline, 200).with_text(text)
    }
}

fn changed(o: KeyOutcome) -> TextEdit {
    match o {
        KeyOutcome::Changed(e) => e,
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[test]
fn insert_at_cursor() {
    let e = changed(apply_key(&at("ac", 1, false), "b", Some("b"), false));
    assert_eq!((e.text.as_str(), e.cursor), ("abc", 2));
}

#[test]
fn backspace_at_start_is_noop() {
    let e = at("ab", 0, false);
    assert_eq!(changed(apply_key(&e, "backspace", None, false)), e);
    let e = changed(apply_key(&at("ab", 2, false), "backspace", None, false));
    assert_eq!((e.text.as_str(), e.cursor), ("a", 1));
}

#[test]
fn left_right_clamp() {
    let e = at("ab", 0, false);
    assert_eq!(changed(apply_key(&e, "left", None, false)).cursor, 0);
    let e = at("ab", 2, false);
    assert_eq!(changed(apply_key(&e, "right", None, false)).cursor, 2);
    assert_eq!(changed(apply_key(&e, "left", None, false)).cursor, 1);
}

#[test]
fn home_end_work_per_line() {
    let e = at("ab\ncde\nf", 5, true);
    assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 3);
    assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 6);
    let e = at("ab\ncde", 1, true);
    assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 0);
    assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 2);
}

#[test]
fn enter_inserts_newline_when_multiline() {
    let e = changed(apply_key(&at("ab", 1, true), "enter", Some("\n"), false));
    assert_eq!((e.text.as_str(), e.cursor), ("a\nb", 2));
    assert_eq!(
        apply_key(&at("ab", 1, false), "enter", Some("\n"), false),
        KeyOutcome::Submit
    );
}

#[test]
fn cmd_enter_submits_multiline() {
    assert_eq!(
        apply_key(&at("ab", 1, true), "enter", Some("\n"), true),
        KeyOutcome::Submit
    );
}

#[test]
fn paste_normalises_newlines() {
    let multi = at("ab", 1, true).paste("x\r\ny\rz");
    assert_eq!((multi.text.as_str(), multi.cursor), ("ax\ny\nzb", 6));
    let single = at("ab", 1, false).paste("x\r\ny\nz");
    assert_eq!(single.text, "ax y zb");
}

#[test]
fn max_chars_is_respected() {
    let e = TextEdit::new(false, 3).with_text("abcdef");
    assert_eq!(e.text, "abc");
    let e = changed(apply_key(&e, "d", Some("d"), false));
    assert_eq!(e.text, "abc");
    let e = TextEdit::new(false, 4).with_text("ab").paste("cdefg");
    assert_eq!((e.text.as_str(), e.cursor), ("abcd", 4));
}

#[test]
fn non_ascii_cursor_moves_by_char() {
    let e = TextEdit::new(false, 200).with_text("Café");
    let e = changed(apply_key(&e, "left", None, false));
    let e = changed(apply_key(&e, "backspace", None, false));
    assert_eq!((e.text.as_str(), e.cursor), ("Caé", 2));
}

#[test]
fn other_keys_and_shortcuts() {
    let e = at("ab", 1, false);
    assert_eq!(apply_key(&e, "escape", None, false), KeyOutcome::Cancel);
    assert_eq!(apply_key(&e, "v", Some("v"), true), KeyOutcome::Paste);
    assert_eq!(apply_key(&e, "a", Some("a"), true), KeyOutcome::Ignore);
    assert_eq!(apply_key(&e, "tab", Some("\t"), false), KeyOutcome::Ignore);
}

#[test]
fn visual_rows_wraps_long_line_at_space() {
    let (rows, r, c) = visual_rows("aaa bbb ccc", 11, 8);
    assert_eq!(rows, ["aaa bbb ", "ccc"]);
    assert_eq!((r, c), (1, 3));
}

#[test]
fn visual_rows_hard_breaks_long_word() {
    let (rows, _, _) = visual_rows("abcdefghij", 0, 4);
    assert_eq!(rows, ["abcd", "efgh", "ij"]);
}

#[test]
fn caret_maps_to_wrapped_row_and_col() {
    // "aaa bbb " | "ccc": cursor 8 is the start of row 1, cursor 7 the end of row 0's text.
    let (_, r, c) = visual_rows("aaa bbb ccc", 8, 8);
    assert_eq!((r, c), (1, 0));
    let (_, r, c) = visual_rows("aaa bbb ccc", 7, 8);
    assert_eq!((r, c), (0, 7));
    let (_, r, c) = visual_rows("ab\ncd efgh", 8, 4);
    assert_eq!((r, c), (2, 2));
}

#[test]
fn caret_at_end_of_line_with_newline() {
    let (rows, r, c) = visual_rows("ab\ncd", 2, 10);
    assert_eq!(rows, ["ab", "cd"]);
    assert_eq!((r, c), (0, 2));
    let (rows, r, c) = visual_rows("ab\n", 3, 10);
    assert_eq!(rows, ["ab", ""]);
    assert_eq!((r, c), (1, 0));
}

#[test]
fn single_line_window_follows_caret() {
    assert_eq!(single_line_window("abc", 3, 10), ("abc".into(), 3));
    assert_eq!(single_line_window("abcdefghij", 10, 4), ("ghij".into(), 4));
    assert_eq!(single_line_window("abcdefghij", 2, 4), ("abcd".into(), 2));
}

#[test]
fn visual_rows_multibyte_safe() {
    let (rows, r, c) = visual_rows("Café au lait", 12, 5);
    assert_eq!(rows, ["Café ", "au ", "lait"]);
    assert_eq!((r, c), (2, 4));
    let (rows, r, c) = visual_rows("データ分析です", 7, 3);
    assert_eq!(rows, ["データ", "分析で", "す"]);
    assert_eq!((r, c), (2, 1));
}

#[test]
fn paste_drops_control_chars() {
    let e = at("ab", 1, true).paste("x\ty\u{7}z\u{1b}\n");
    assert_eq!(e.text, "ax yz\nb");
    assert_eq!(at("", 0, false).paste("a\tb\u{0}").text, "a b");
}

#[test]
fn paste_in_middle_of_non_ascii() {
    let e = at("Café日本", 4, false).paste("éü");
    assert_eq!((e.text.as_str(), e.cursor), ("Cafééü日本", 6));
}

#[test]
fn home_end_on_non_ascii() {
    let e = at("日本\nCafé", 7, true);
    assert_eq!(changed(apply_key(&e, "home", None, false)).cursor, 3);
    assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 7);
    let e = at("日本\nCafé", 1, true);
    assert_eq!(changed(apply_key(&e, "end", None, false)).cursor, 2);
}

#[test]
fn max_chars_caps_enter_newline() {
    let e = TextEdit::new(true, 2).with_text("ab");
    let e = changed(apply_key(&e, "enter", Some("\n"), false));
    assert_eq!(e.text, "ab");
}
