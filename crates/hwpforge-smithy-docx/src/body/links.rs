//! Conservative external text hyperlink selection after effective formatting and measurement.
use super::*;
use hwpforge_core::Control;

pub(super) struct State {
    targets: HashMap<String, (Rc<str>, bool)>,
    target_bytes: usize,
    pub(super) links: Vec<Link>,
}
impl State {
    pub(super) fn new(targets: HashMap<String, Target>) -> Self {
        let targets = targets
            .into_iter()
            .filter_map(|(id, target)| match target {
                Target::External(url) if absolute_target(&url) => {
                    let anchorable = !url.split_once(':').unwrap().0.eq_ignore_ascii_case("mailto")
                        && !url.contains('#');
                    Some((id, (Rc::from(url), anchorable)))
                }
                _ => None,
            })
            .collect();
        Self { targets, target_bytes: 0, links: Vec::new() }
    }
    fn candidate_target(&self, id: &str, anchor: Option<&str>) -> Option<Rc<str>> {
        self.targets
            .get(id)
            .filter(|(_, anchorable)| {
                anchor.is_none_or(|anchor| {
                    *anchorable
                        && !anchor
                            .chars()
                            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '#'))
                })
            })
            .map(|(target, _)| Rc::clone(target))
    }
}
pub(super) struct Link {
    start: usize,
    pub(super) end: Option<usize>,
    target: Option<Rc<str>>,
    anchor: Option<String>,
    complex: bool,
    location: Location,
    position: (usize, usize),
    attributes: Vec<&'static str>,
}
fn absolute_target(target: &str) -> bool {
    if target.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return false;
    }
    let Some((scheme, rest)) = target.split_once(':') else { return false };
    if scheme.eq_ignore_ascii_case("mailto") {
        return !rest.split(['?', '#']).next().unwrap_or("").is_empty();
    }
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && rest
            .strip_prefix("//")
            .is_some_and(|value| !value.split(['/', '?', '#']).next().unwrap_or("").is_empty())
}
impl Body<'_> {
    fn link_state(&self) -> Option<&State> {
        match &self.stack.first()?.node {
            Node::Document(state) => Some(state),
            _ => None,
        }
    }
    pub(super) fn link_state_mut(&mut self) -> Option<&mut State> {
        match &mut self.stack.first_mut()?.node {
            Node::Document(state) => Some(state),
            _ => None,
        }
    }
    pub(super) fn take_links(&mut self) -> Vec<Link> {
        self.link_state_mut().map_or_else(Vec::new, |s| std::mem::take(&mut s.links))
    }
    pub(super) fn observe_link_content(&mut self, e: &Element) {
        // Formatting descendants are interpreted by the existing resolver. All
        // other wrappers/objects leave evidence even if their output is excluded.
        if self.stack.last().is_some_and(|f| f.properties) || is_neutral_word_markup(e, None) {
            return;
        }
        if e.namespace_id == W_NS.0
            && matches!(
                e.name.as_str(),
                "r" | "rPr" | "t" | "tab" | "cr" | "noBreakHyphen" | "softHyphen"
            )
        {
            return;
        }
        if e.namespace_id == W_NS.0
            && e.name == "br"
            && !matches!(attr(e, "type"), Some("page" | "column"))
        {
            return;
        }
        let Some((root, frames)) = self.stack.split_first_mut() else { return };
        if let Node::Document(state) = &mut root.node {
            for frame in frames {
                if let Node::Hyperlink(index) = frame.node {
                    state.links[index].complex = true;
                }
            }
        }
    }
    pub(super) fn begin_link(&mut self, e: &Element, frame: &mut Frame) -> Result<()> {
        if !self.main
            || self.resolver.is_none()
            || self.paragraph.is_none()
            || !self.visible()
            || self.link_state().is_none()
        {
            return self.warn(
                Kind::LinkTargetOmitted,
                &frame.location,
                || "Hyperlink target discarded; run text retained",
                "hyperlink_target",
                "keep_text",
            );
        }
        admit_count(
            self.part,
            &frame.location,
            "hyperlinks",
            self.link_state().unwrap().links.len(),
            MAX_RUNS,
        )?;
        let nested = self.stack.iter().any(|f| matches!(f.node, Node::Hyperlink(_)));
        let anchor = attr(e, "anchor").filter(|v| !v.is_empty());
        let target = attribute(e, R_NS.0, "id")
            .and_then(|id| self.link_state().unwrap().candidate_target(id, anchor));
        let attributes = ["tooltip", "tgtFrame", "history"]
            .into_iter()
            .filter(|name| !is_neutral_word_markup(e, Some(name)))
            .filter_map(|name| attr(e, name).filter(|v| !v.is_empty()).map(|_| name))
            .collect();
        let position = self.resolver.as_mut().unwrap().warning_position(self.warnings);
        frame.node = Node::Hyperlink(self.link_state().unwrap().links.len());
        let start = self.paragraph.as_ref().unwrap().runs.len();
        let complex = nested || self.run.is_some() || attr(e, "docLocation").is_some();
        self.link_state_mut().unwrap().links.push(Link {
            start,
            end: None,
            target,
            anchor: anchor.map(str::to_owned),
            complex,
            location: frame.location.clone(),
            position,
            attributes,
        });
        Ok(())
    }
    pub(super) fn resolve_links(&mut self, links: &mut [Link], p: &Paragraph) -> Result<()> {
        for link in links {
            let l = &*link;
            let end = l.end.unwrap_or(l.start);
            let runs = p.runs.get(l.start..end).unwrap_or(&[]);
            let shapes = &self.resolver.as_ref().unwrap().registry.char_shapes;
            let shape = runs.first().and_then(|r| shapes.get(r.char_shape_id.get()));
            let next_break = self.breaks.partition_point(|(at, _)| *at <= l.start);
            let eligible = !l.complex
                && l.target.is_some()
                && shape.is_some()
                && runs.iter().all(|r| {
                    r.content.as_text().is_some() && shapes.get(r.char_shape_id.get()) == shape
                })
                && runs.iter().any(|r| r.content.as_text().is_some_and(|t| !t.is_empty()))
                && self.breaks.get(next_break).is_none_or(|(at, _)| *at >= end);
            let location = l.location.clone();
            let position = l.position;
            if !eligible {
                link.target = None;
                self.defer_field_loss(
                    Kind::LinkTargetOmitted,
                    &location,
                    position,
                    "hyperlink_target",
                    "keep_text",
                    "Hyperlink target discarded; run text retained",
                )?;
            } else {
                // Relationship strings are shared until this bounded expansion into Core.
                // Keep the counter on the document, including across paragraph fragments.
                let state = self.link_state_mut().unwrap();
                let target_len =
                    link.target.as_ref().unwrap().len().saturating_add(
                        link.anchor.as_ref().map_or(0, |a| a.len().saturating_add(1)),
                    );
                let observed = state.target_bytes.saturating_add(target_len);
                if observed > xml::MAX_TEXT_BYTES {
                    return Err(DocxError::Limit {
                        part: quote(self.part),
                        element: quote(&location),
                        resource: "expanded hyperlink target bytes",
                        observed,
                        limit: xml::MAX_TEXT_BYTES,
                    });
                }
                state.target_bytes = observed;
                if let Some(anchor) = link.anchor.take() {
                    link.target =
                        Some(Rc::from(format!("{}#{anchor}", link.target.as_ref().unwrap())));
                }
                for name in link.attributes.clone() {
                    self.defer_field_loss(
                        Kind::AttributeOmitted,
                        &location,
                        position,
                        "unsupported_attribute",
                        "ignore",
                        &format!("Attribute '{name}' is not applied"),
                    )?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn replace_links(
        &self,
        links: &[Link],
        p: &mut Paragraph,
        start: usize,
        end: usize,
    ) -> Result<()> {
        // Source starts are ordered. Only visit candidates in this fragment;
        // closed links and unrelated fragments never require repeated scans.
        let first = links.partition_point(|l| l.start < start);
        let last = links.partition_point(|l| l.start < end);
        let mut output = Vec::new();
        for l in links[first..last].iter().rev() {
            let Some(url) = &l.target else { continue };
            let Some(last) = l.end else { continue };
            if l.start < start || last > end {
                continue;
            }
            let range = l.start - start..last - start;
            let runs = &p.runs[range.clone()];
            let id = runs[0].char_shape_id;
            let len = runs
                .iter()
                .try_fold(0usize, |sum, r| sum.checked_add(r.content.as_text().unwrap().len()))
                .filter(|n| *n <= xml::MAX_TEXT_BYTES)
                .ok_or_else(|| {
                    DocxError::invalid(self.part, &l.location, "hyperlink text size overflow")
                })?;
            // Drain suffixes from the back so each source run moves once,
            // instead of repeatedly shifting all already-replaced trailing runs.
            output.extend(p.runs.drain(range.end..).rev());
            let mut text = String::with_capacity(len);
            for r in p.runs.drain(range) {
                text.push_str(r.content.as_text().unwrap());
            }
            output.push(Run {
                char_shape_id: id,
                content: RunContent::Control(Box::new(Control::Hyperlink {
                    url: url.to_string(),
                    text,
                })),
            });
        }
        if !output.is_empty() {
            output.extend(p.runs.drain(..).rev());
            output.reverse();
            p.runs = output;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 이것을 실패시키는 것: 보존되지 않은 후보의 주소에 anchor를 미리 결합한다.
    #[test]
    fn anchored_candidates_share_the_relationship_until_admitted() {
        let url = "https://example.org/".to_owned() + &"a".repeat(100_000);
        let state = State::new(HashMap::from([("a".into(), Target::External(url.clone()))]));
        let original = &state.targets["a"].0;
        let candidates: Vec<_> =
            (0..2000).map(|_| state.candidate_target("a", Some("part")).unwrap()).collect();
        assert!(candidates.iter().all(|candidate| Rc::ptr_eq(original, candidate)));
        assert!(candidates.iter().all(|candidate| candidate.as_ref() == url));
        assert_eq!(state.target_bytes, 0);
    }
}
