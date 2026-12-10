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
    state.html_open.push("u".into());
    open_html_error(state.handle_definition_event(Event::End(TagEnd::Paragraph)));
}

// 이것을 실패시키는 것: 정의 끝의 html_closed 호출 한 줄 삭제.
#[test]
fn definition_end_checks_open_html() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.html_open.push("u".into());
    open_html_error(state.handle_definition_event(Event::End(TagEnd::FootnoteDefinition)));
}

// 이것을 실패시키는 것: HTML 블록 끝의 html_closed 호출 한 줄 삭제.
#[test]
fn html_block_checks_open_html() {
    let (mapping, mut registry) = resolve_mapping(&builtin_default().unwrap()).unwrap();
    let mut state = DecoderState::new(&mapping, &mut registry);
    state.start_footnote_definition("a").unwrap();
    state.html_open.push("u".into());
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
    state.push_definition_text("앞").unwrap();
    state.handle_definition_event(Event::End(TagEnd::Paragraph)).unwrap();
    state.handle_definition_event(Event::Start(Tag::Paragraph)).unwrap();
    state.push_definition_text("뒤").unwrap();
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
    state.handle_definition_event(Event::Start(Tag::Paragraph)).unwrap();
    state.push_definition_text("뒤").unwrap();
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
    state.push_definition_text("남은 글").unwrap();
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
