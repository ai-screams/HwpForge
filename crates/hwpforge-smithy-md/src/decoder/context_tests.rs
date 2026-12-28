use super::*;
use hwpforge_blueprint::builtins::builtin_default;

fn open_html_error(result: MdResult<()>) {
    assert_eq!(
        result.unwrap_err().to_string(),
        "unsupported markdown structure: HTML <u> is not closed"
    );
}

// 이것을 실패시키는 것: 정의 문단 끝의 html_closed 호출 한 줄 삭제.
#[test]
fn definition_paragraph_checks_open_html() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.frame.html_open.push("u".into());
    open_html_error(state.handle_event(Event::End(TagEnd::Paragraph)));
}

// 이것을 실패시키는 것: 정의 끝의 html_closed 호출 한 줄 삭제.
#[test]
fn definition_end_checks_open_html() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.frame.html_open.push("u".into());
    open_html_error(state.handle_event(Event::End(TagEnd::FootnoteDefinition)));
}

// 이것을 실패시키는 것: HTML 블록 끝의 html_closed 호출 한 줄 삭제.
#[test]
fn html_block_checks_open_html() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.frame.html_open.push("u".into());
    state.frame.html_block =
        Some(HtmlBlock { text: "주석".into(), fragments: vec![(0..6, 0..6)] });
    open_html_error(state.end_html_block());
}

// 이것을 실패시키는 것: Markdown 문단 끝의 정의 문단 확정 한 줄 삭제.
#[test]
fn definition_paragraph_is_settled_at_markdown_end() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.push_text("앞").unwrap();
    state.handle_event(Event::End(TagEnd::Paragraph)).unwrap();
    state.handle_event(Event::Start(Tag::Paragraph)).unwrap();
    state.push_text("뒤").unwrap();
    state.finish_footnote_definition().unwrap();
    let definition = &state.note_definitions[&UniCase::new("a".to_string())];
    assert_eq!(
        definition.paragraphs.iter().map(Paragraph::text_content).collect::<Vec<_>>(),
        ["앞", "뒤"]
    );
    assert_eq!(definition.cost, 262);
}

// 이것을 실패시키는 것: HTML 블록 끝의 정의 문단 확정 한 줄 삭제.
#[test]
fn definition_paragraph_is_settled_at_html_end() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.frame.html_block = Some(HtmlBlock { text: "앞".into(), fragments: vec![(0..3, 0..3)] });
    state.end_html_block().unwrap();
    state.handle_event(Event::Start(Tag::Paragraph)).unwrap();
    state.push_text("뒤").unwrap();
    state.finish_footnote_definition().unwrap();
    let definition = &state.note_definitions[&UniCase::new("a".to_string())];
    assert_eq!(
        definition.paragraphs.iter().map(Paragraph::text_content).collect::<Vec<_>>(),
        ["앞", "뒤"]
    );
    assert_eq!(definition.cost, 262);
}

// 이것을 실패시키는 것: 정의 종료에서 남은 문단의 확정 한 줄 삭제.
#[test]
fn definition_end_settles_the_remaining_paragraph() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.push_text("남은 글").unwrap();
    state.finish_footnote_definition().unwrap();
    let definition = &state.note_definitions[&UniCase::new("a".to_string())];
    assert_eq!(
        definition.paragraphs.iter().map(Paragraph::text_content).collect::<Vec<_>>(),
        ["남은 글"]
    );
    assert_eq!(definition.cost, 138);
}

// 이것을 실패시키는 것: 정의 진입마다 이미 쌓인 본문 문단 전체를 복제하기.
#[test]
#[cfg_attr(coverage, ignore)]
fn alternating_body_and_definitions_grow_linearly() {
    let input = |n| {
        let mut input = String::new();
        for i in 0..n {
            use std::fmt::Write;
            writeln!(input, "{}[^a{i}]\n\n[^a{i}]: 주석\n", "본문".repeat(160)).unwrap();
        }
        input
    };
    let inputs = [input(600), input(2400)];
    let mut times = [Vec::new(), Vec::new()];
    for _ in 0..3 {
        for (index, input) in inputs.iter().enumerate() {
            let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
            let mut state = DecoderState::new(&mapping, &mut registry);
            let started = std::time::Instant::now();
            state.decode_markdown(input, 0).unwrap();
            let elapsed = started.elapsed();
            assert!(elapsed < std::time::Duration::from_secs(3), "{elapsed:?}");
            assert_eq!(state.frame.paragraphs.len(), [600, 2400][index]);
            assert_eq!(state.note_definitions.len(), [600, 2400][index]);
            assert_eq!(
                state.note_definitions.values().map(|definition| definition.cost).sum::<usize>(),
                [80400, 321600][index]
            );
            times[index].push(elapsed);
        }
    }
    times.iter_mut().for_each(|times| times.sort());
    assert!(times[1][1].as_secs_f64() < 8.0 * times[0][1].as_secs_f64().max(1e-3), "{times:?}");
}

// 이것을 실패시키는 것: 정의 진입 전에 본문 목록 또는 항목을 비우거나 항목 플래그를 버리기.
#[test]
fn definition_preserves_body_list() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.frame.list_stack.push(ListState {
        kind: ListItemKind::Number,
        level: 2,
        start: Some(7),
        group: None,
    });
    state.frame.pending_items.push(PendingItem {
        kind: ListItemKind::Number,
        level: 2,
        checked: Some(true),
        emitted_paragraph: true,
    });
    state.frame.in_item = true;
    state.start_footnote_definition("a").unwrap();
    assert!(state.frame.list_stack.is_empty());
    assert!(state.frame.pending_items.is_empty());
    assert!(!state.frame.in_item);
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    assert_eq!(state.frame.list_stack.len(), 1);
    let list = &state.frame.list_stack[0];
    assert_eq!(
        (list.kind, list.level, list.start, list.group),
        (ListItemKind::Number, 2, Some(7), None)
    );
    assert_eq!(state.frame.pending_items.len(), 1);
    let item = &state.frame.pending_items[0];
    assert_eq!(
        (item.kind, item.level, item.checked, item.emitted_paragraph),
        (ListItemKind::Number, 2, Some(true), true)
    );
    assert!(state.frame.in_item);
}

// 이것을 실패시키는 것: 본문의 인용 깊이를 정의에 넘기거나 복귀 때 버리기.
#[test]
fn definition_preserves_body_quote() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.frame.blockquote_depth = 2;
    state.start_footnote_definition("a").unwrap();
    assert_eq!(state.frame.blockquote_depth, 0);
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    assert_eq!(state.frame.blockquote_depth, 2);
}

// 이것을 실패시키는 것: 본문 표를 정의에 넘기거나 보관된 칸 또는 행 상태를 버리기.
#[test]
fn definition_preserves_body_table() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    let mut table = TableBuilder::new();
    table.start_row();
    table.start_spanned_cell(2, 1);
    table.push_text_with_style("칸 앞", mapping.body.char_shape_id);
    table.html = Some((HtmlTableAt::Cell, 2));
    state.frame.tables.push(table);
    state.start_footnote_definition("a").unwrap();
    assert!(state.frame.tables.is_empty());
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    assert_eq!(state.frame.tables.len(), 1);
    let table = &state.frame.tables[0];
    assert!(table.row_open);
    assert_eq!(table.html, Some((HtmlTableAt::Cell, 2)));
    let cell = table.current_cell.as_ref().unwrap();
    assert_eq!((cell.col_span, cell.row_span), (2, 1));
    assert_eq!(
        cell.runs.iter().filter_map(|run| run.content.plain_text()).collect::<Vec<_>>(),
        ["칸 앞"]
    );
}

// 이것을 실패시키는 것: 정의 진입 때 코드·그림·HTML 블록을 버리거나 정의에 넘기기.
#[test]
fn definition_preserves_body_block_builders() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.frame.in_code_block = true;
    state.frame.pending_image =
        Some(PendingImage { dest_url: "photo.png".into(), alt: "그림 앞".into() });
    state.frame.html_block =
        Some(HtmlBlock { text: "<u>앞".into(), fragments: vec![(0..6, 3..9)] });
    state.start_footnote_definition("a").unwrap();
    assert!(!state.frame.in_code_block);
    assert!(state.frame.pending_image.is_none());
    assert!(state.frame.html_block.is_none());
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    assert!(state.frame.in_code_block);
    let image = state.frame.pending_image.as_ref().unwrap();
    assert_eq!((&*image.dest_url, &*image.alt), ("photo.png", "그림 앞"));
    let block = state.frame.html_block.as_ref().unwrap();
    assert_eq!(block.text, "<u>앞");
    assert_eq!(block.fragments, [(0..6, 3..9)]);
}

// 이것을 실패시키는 것: finish의 미종료 정의 거부 조건 삭제.
#[test]
fn finish_rejects_unclosed_definition() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    assert_eq!(
        state.finish().unwrap_err().to_string(),
        "unsupported markdown structure: footnote definition was not properly closed"
    );
}

// 이것을 실패시키는 것: 본문 링크·문단을 정의에 넘기거나 보관된 링크의 글·범위를 버리기.
#[test]
fn definition_preserves_body_link_and_paragraph() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.push_text("본문").unwrap();
    state.frame.pending_link = Some(PendingLink {
        dest_url: "https://example.invalid/".into(),
        text: "링크 앞".into(),
        range: 3..17,
    });
    state.start_footnote_definition("a").unwrap();
    assert!(state.frame.pending_link.is_none());
    assert!(state.frame.current.is_none());
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    let link = state.frame.pending_link.as_ref().unwrap();
    assert_eq!(
        (&*link.dest_url, &*link.text, link.range.clone()),
        ("https://example.invalid/", "링크 앞", 3..17)
    );
    let paragraph = state.frame.current.take().unwrap().build();
    assert_eq!(paragraph.text_content(), "본문");
    assert_eq!(paragraph.para_shape_id.get(), 0);
}

// 이것을 실패시키는 것: 본문의 각 서식 계수 또는 열린 태그를 정의에 넘기거나 복귀 때 버리기.
#[test]
fn definition_preserves_body_inline_formats() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.frame.fmt_bold = 1;
    state.frame.fmt_italic = 2;
    state.frame.fmt_strike = 3;
    state.frame.fmt_underline = 4;
    state.frame.fmt_sup = 5;
    state.frame.fmt_sub = 6;
    state.frame.html_open = vec!["u".into(), "strong".into()];
    state.start_footnote_definition("a").unwrap();
    assert_eq!(
        [
            state.frame.fmt_bold,
            state.frame.fmt_italic,
            state.frame.fmt_strike,
            state.frame.fmt_underline,
            state.frame.fmt_sup,
            state.frame.fmt_sub
        ],
        [0, 0, 0, 0, 0, 0]
    );
    assert!(state.frame.html_open.is_empty());
    state.push_text("주석").unwrap();
    state.finish_footnote_definition().unwrap();
    assert_eq!(
        [
            state.frame.fmt_bold,
            state.frame.fmt_italic,
            state.frame.fmt_strike,
            state.frame.fmt_underline,
            state.frame.fmt_sup,
            state.frame.fmt_sub
        ],
        [1, 2, 3, 4, 5, 6]
    );
    assert_eq!(state.frame.html_open, ["u", "strong"]);
}

// 공개 입력에서는 원문 토큰과 가공한 칸 글의 참조 개수가 같다.
// 이것을 실패시키는 것: 두 참조 범위 목록의 길이 검사 삭제하기.
#[test]
fn html_cell_reference_range_counts_must_match() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    for (raw, ranges) in [("X[^a]", vec![]), ("X", std::iter::once(0..4).collect::<Vec<_>>())] {
        let error = state.push_cell_text(raw, &ranges).unwrap_err();
        assert!(matches!(error, MdError::UnsupportedStructure { ref detail }
            if detail == "HTML cell note reference ranges do not match text"));
        assert!(state.frame.pending_notes.is_empty());
        assert!(state.frame.current.is_none());
    }
}
