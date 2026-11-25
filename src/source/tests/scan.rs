//! The byte scanners alone: lines across frames, a line over the cap, and list pages cut
//! anywhere.

use super::super::scan::{Field, LineEnd, Lines, Malformed, Page, PageEnd, nesting};

/// What a body's lines came to: each line's bytes, `None` for one too large.
fn lines_of(cap: usize, frames: &[&[u8]], held: &mut usize) -> (Vec<Option<Vec<u8>>>, bool) {
    let mut lines = Lines::new(cap);
    let mut out = Vec::new();
    for frame in frames {
        let mut rest = *frame;
        while !rest.is_empty() {
            let (taken, end) = lines.feed(rest);
            assert!(taken > 0);
            rest = &rest[taken..];
            *held = (*held).max(lines.held());
            match end {
                LineEnd::Open => {}
                LineEnd::Line => {
                    out.push(Some(lines.line().to_vec()));
                    lines.clear();
                }
                LineEnd::TooLarge => out.push(None),
            }
        }
    }
    (out, lines.partial())
}

const BODY: &[u8] = b"{\"type\":\"ADDED\",\"object\":{\"a\":\"x\\ny\"}}\n{\"b\":[1,2]}\n{}\n";

fn expected() -> Vec<Option<Vec<u8>>> {
    BODY.split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| Some(line.to_vec()))
        .collect()
}

#[test]
fn a_body_split_at_every_byte_across_two_frames() {
    for at in 0..=BODY.len() {
        let (a, b) = BODY.split_at(at);
        let mut held = 0;
        assert_eq!(
            lines_of(64, &[a, b], &mut held),
            (expected(), false),
            "{at}"
        );
    }
}

#[test]
fn a_body_split_at_every_pair_of_bytes_across_three_frames() {
    for first in 0..=BODY.len() {
        for second in first..=BODY.len() {
            let frames = [&BODY[..first], &BODY[first..second], &BODY[second..]];
            let mut held = 0;
            assert_eq!(lines_of(64, &frames, &mut held), (expected(), false));
        }
    }
}

#[test]
fn a_line_over_the_cap_is_skipped_without_being_held() {
    let cap = 16;
    let long = [b'x'; 100];
    let mut body = long.to_vec();
    body.extend_from_slice(b"\n{\"good\":1}\n");
    for size in [1, 3, 7, 16, 17, 50, body.len()] {
        let frames: Vec<&[u8]> = body.chunks(size).collect();
        let mut held = 0;
        let (out, partial) = lines_of(cap, &frames, &mut held);
        assert_eq!(out, [None, Some(b"{\"good\":1}".to_vec())], "{size}");
        assert!(!partial);
        assert!(held <= cap, "{held} held of {size}");
    }
}

#[test]
fn a_line_exactly_at_the_cap_is_kept_and_one_past_it_is_not() {
    let mut held = 0;
    let at = [b'x'; 16];
    let mut body = at.to_vec();
    body.push(b'\n');
    assert_eq!(lines_of(16, &[&body], &mut held).0, [Some(at.to_vec())]);
    let past = [b'x'; 17];
    let mut body = past.to_vec();
    body.push(b'\n');
    assert_eq!(lines_of(16, &[&body], &mut held).0, [None]);
    assert!(held <= 16);
}

#[test]
fn a_body_that_ends_mid_line_is_partial() {
    let mut held = 0;
    assert!(lines_of(64, &[b"{\"a\":1}\n{\"b\""], &mut held).1);
    assert!(lines_of(4, &[b"{\"a\":1}\n{\"bbbbbb\""], &mut held).1);
    assert!(!lines_of(64, &[b"{\"a\":1}\n"], &mut held).1);
}

/// What a page came to: the items (`None` for one too large) and the fields, in order.
#[derive(PartialEq, Eq, Debug)]
enum Piece {
    Item(Option<Vec<u8>>),
    Field(Field, Vec<u8>),
}

fn page_of(
    caps: (usize, usize),
    frames: &[&[u8]],
    held: &mut usize,
) -> Result<(Vec<Piece>, bool), Malformed> {
    let mut page = Page::new(caps.0, caps.1);
    let mut out = Vec::new();
    for frame in frames {
        let mut rest = *frame;
        while !rest.is_empty() {
            let (taken, end) = page.feed(rest)?;
            rest = &rest[taken..];
            *held = (*held).max(page.held());
            match end {
                PageEnd::Open | PageEnd::Closed => {}
                PageEnd::Item => out.push(Piece::Item(Some(page.piece().to_vec()))),
                PageEnd::ItemTooLarge => out.push(Piece::Item(None)),
                PageEnd::Field(field) => out.push(Piece::Field(field, page.piece().to_vec())),
            }
            if matches!(end, PageEnd::Item | PageEnd::Field(_)) {
                page.clear();
            }
        }
    }
    Ok((out, page.closed()))
}

const PAGE: &[u8] = br#" { "kind" : "IncidentList", "other": {"items": [1, "]}"], "x": "\"{"},
 "apiVersion":"kausa.fedeam.com/v1alpha1","n":-1.5e3,"t":true,
 "items":[ {"a":"}\\\"]"} , {"b":{"c":[{}]}} ],"metadata":{"continue":"abc","resourceVersion":"9"},
 "itemsX": null } "#;

fn page_expected() -> Vec<Piece> {
    vec![
        Piece::Field(Field::Kind, br#""IncidentList""#.to_vec()),
        Piece::Field(
            Field::ApiVersion,
            br#""kausa.fedeam.com/v1alpha1""#.to_vec(),
        ),
        Piece::Item(Some(br#"{"a":"}\\\"]"}"#.to_vec())),
        Piece::Item(Some(br#"{"b":{"c":[{}]}}"#.to_vec())),
        Piece::Field(
            Field::Metadata,
            br#"{"continue":"abc","resourceVersion":"9"}"#.to_vec(),
        ),
    ]
}

#[test]
fn a_page_split_at_every_byte_across_two_frames() {
    for at in 0..=PAGE.len() {
        let (a, b) = PAGE.split_at(at);
        let mut held = 0;
        assert_eq!(
            page_of((64, 64), &[a, b], &mut held),
            Ok((page_expected(), true)),
            "{at}"
        );
    }
}

#[test]
fn a_page_byte_by_byte() {
    let frames: Vec<&[u8]> = PAGE.chunks(1).collect();
    let mut held = 0;
    assert_eq!(
        page_of((64, 64), &frames, &mut held),
        Ok((page_expected(), true))
    );
}

#[test]
fn an_item_over_the_cap_is_dropped_and_the_next_one_kept() {
    let body = format!(
        r#"{{"items":[{{"big":"{}"}},{{"ok":1}}],"kind":"IncidentList"}}"#,
        "y".repeat(200)
    );
    for size in [1, 5, 64, body.len()] {
        let frames: Vec<&[u8]> = body.as_bytes().chunks(size).collect();
        let mut held = 0;
        let got = page_of((32, 32), &frames, &mut held);
        assert_eq!(
            got,
            Ok((
                vec![
                    Piece::Item(None),
                    Piece::Item(Some(br#"{"ok":1}"#.to_vec())),
                    Piece::Field(Field::Kind, br#""IncidentList""#.to_vec()),
                ],
                true
            ))
        );
        assert!(held <= 32, "{held}");
    }
}

#[test]
fn items_null_is_no_items() {
    let mut held = 0;
    assert_eq!(
        page_of((64, 64), &[br#"{"items":null}"#], &mut held),
        Ok((vec![], true))
    );
    assert_eq!(
        page_of((64, 64), &[br#"{"items" : null , "kind":"K"}"#], &mut held),
        Ok((vec![Piece::Field(Field::Kind, br#""K""#.to_vec())], true))
    );
    assert_eq!(
        page_of((64, 64), &[br#"{"items":nope}"#], &mut held),
        Err(Malformed)
    );
}

#[test]
fn what_a_list_is_not() {
    let malformed: [&[u8]; 9] = [
        b"[]",
        br#"{"items":[1]}"#,
        br#"{"items":{}}"#,
        br#"{"items":[],"items":[]}"#,
        br#"{"kind" "x"}"#,
        br#"{"kind":"x",}"#,
        br#"{}x"#,
        br#"{"items":[{}{}]}"#,
        br#"{"metadata":"0123456789abcdefXYZ"}"#,
    ];
    for bytes in malformed {
        let mut held = 0;
        assert_eq!(
            page_of((64, 16), &[bytes], &mut held),
            Err(Malformed),
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn a_page_that_ends_before_its_brace_is_not_closed() {
    let mut held = 0;
    let cut = &PAGE[..PAGE.len() - 3];
    assert_eq!(
        page_of((64, 64), &[cut], &mut held).map(|(_, closed)| closed),
        Ok(false)
    );
}

#[test]
fn a_long_key_or_an_escaped_one_is_none_of_the_list_s() {
    let mut held = 0;
    assert_eq!(
        page_of(
            (64, 64),
            &[br#"{"kindkindkindkind":"a","\u006bind":"c","kind":"b","items":[]}"#],
            &mut held
        ),
        Ok((vec![Piece::Field(Field::Kind, br#""b""#.to_vec())], true))
    );
}

#[test]
fn the_nesting_of_bytes_skips_strings_and_needs_balanced_brackets() {
    let cases: [(&[u8], Option<usize>); 9] = [
        (b"1", Some(0)),
        (b"{}", Some(1)),
        (br#"{"a":[1,{"b":[]}]}"#, Some(4)),
        (br#"{"a":"[[[{{{"}"#, Some(1)),
        (br#"{"a":"\"[[["}"#, Some(1)),
        (br#"{"a":"\\"}"#, Some(1)),
        (b"[[", None),
        (b"[]]", None),
        (br#"{"a":"}"#, None),
    ];
    for (bytes, depth) in cases {
        assert_eq!(nesting(bytes), depth, "{}", String::from_utf8_lossy(bytes));
    }
}
