use std::collections::HashMap;

use blitz_dom::{BaseDocument, NodeId};
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, QualifiedRuleParser,
    RuleBodyItemParser, RuleBodyParser, Token, ToCss as _,
};
use style::shared_lock::ToCssWithGuard;
use style::stylesheets::{CssRule, StylesheetInDocument};

pub const PX_PER_INCH: f32 = 96.0;
pub const PT_PER_INCH: f32 = 72.0;
pub const MM_PER_INCH: f32 = 25.4;
pub const PX_PER_PT: f32 = PX_PER_INCH / PT_PER_INCH; // 1.3333334
pub const PT_PER_PX: f32 = PT_PER_INCH / PX_PER_INCH; // 0.75
pub const PX_PER_MM: f32 = PX_PER_INCH / MM_PER_INCH; // ~3.7795276

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakMode {
    Auto,
    Avoid,
    Page,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NodeBreakHints {
    pub break_inside: Option<BreakMode>,
    pub break_before: Option<BreakMode>,
    pub break_after: Option<BreakMode>,
}

#[derive(Debug, Clone)]
pub struct MarginBoxRule {
    pub area: String,
    pub content_parts: Vec<MarginContentPart>,
    pub font_size_px: f32,
    pub color_css: Option<String>,
}

#[derive(Debug, Clone)]
pub enum MarginContentPart {
    Literal(String),
    CounterPage,
    CounterPages,
}

#[derive(Debug, Clone)]
pub struct PageBoxSpec {
    pub width_px: f32,
    pub height_px: f32,
    pub margin_top_px: f32,
    pub margin_right_px: f32,
    pub margin_bottom_px: f32,
    pub margin_left_px: f32,
}

impl Default for PageBoxSpec {
    fn default() -> Self {
        Self {
            width_px: 210.0 * PX_PER_MM,
            height_px: 297.0 * PX_PER_MM,
            margin_top_px: 15.0 * PX_PER_MM,
            margin_right_px: 15.0 * PX_PER_MM,
            margin_bottom_px: 15.0 * PX_PER_MM,
            margin_left_px: 15.0 * PX_PER_MM,
        }
    }
}

impl PageBoxSpec {
    pub fn content_width_px(&self) -> f32 {
        (self.width_px - self.margin_left_px - self.margin_right_px).max(1.0)
    }

    pub fn content_height_px(&self) -> f32 {
        (self.height_px - self.margin_top_px - self.margin_bottom_px).max(1.0)
    }
}

#[derive(Debug, Clone)]
pub struct BreakStyleRule {
    pub selector: String,
    pub hints: NodeBreakHints,
}

#[derive(Debug, Clone)]
pub struct ExtractedPagedCss {
    pub default_page: PageBoxSpec,
    pub first_page: Option<PageBoxSpec>,
    pub margin_boxes: Vec<MarginBoxRule>,
    pub page_rule_count: usize,
    pub break_rules: Vec<BreakStyleRule>,
}

impl ExtractedPagedCss {
    pub fn spec_for_page(&self, page_index: usize) -> &PageBoxSpec {
        if page_index == 0 {
            self.first_page.as_ref().unwrap_or(&self.default_page)
        } else {
            &self.default_page
        }
    }
}

#[derive(Debug, Clone)]
pub struct StyloPageProbe {
    pub stylesheets_inspected: usize,
    pub page_rules_found: usize,
    pub margin_rules_found: usize,
    pub serialized_rules: Vec<String>,
}

/// Method A: Inspect Stylo's parsed stylesheet AST (`doc.author_stylesheets()`).
/// In Servo/Blitz mode (without `feature = "gecko"`), Stylo gates `@page` and `@top-*`/`@bottom-*`
/// behind `cfg!(feature = "gecko")`, so this yields 0 `CssRule::Page` rules.
pub fn probe_stylo_page_rules(doc: &BaseDocument) -> StyloPageProbe {
    let guard = doc.guard().read();
    let mut probe = StyloPageProbe {
        stylesheets_inspected: 0,
        page_rules_found: 0,
        margin_rules_found: 0,
        serialized_rules: Vec::new(),
    };

    fn walk_rules(
        rules: &[CssRule],
        guard: &style::shared_lock::SharedRwLockReadGuard,
        probe: &mut StyloPageProbe,
    ) {
        for rule in rules {
            match rule {
                CssRule::Page(page_rule) => {
                    probe.page_rules_found += 1;
                    let pr = page_rule.read_with(guard);
                    let mut css = String::new();
                    let _ = pr.to_css(guard, &mut css);
                    probe.serialized_rules.push(css);
                    let nested = pr.rules.read_with(guard);
                    walk_rules(&nested.0, guard, probe);
                }
                CssRule::Margin(_) => {
                    probe.margin_rules_found += 1;
                }
                CssRule::Media(media_rule) => {
                    let rules = media_rule.rules.read_with(guard);
                    walk_rules(&rules.0, guard, probe);
                }
                CssRule::LayerBlock(layer_rule) => {
                    let rules = layer_rule.rules.read_with(guard);
                    walk_rules(&rules.0, guard, probe);
                }
                CssRule::Supports(supports_rule) => {
                    let rules = supports_rule.rules.read_with(guard);
                    walk_rules(&rules.0, guard, probe);
                }
                _ => {}
            }
        }
    }

    for sheet in doc.author_stylesheets() {
        probe.stylesheets_inspected += 1;
        let rules: &[CssRule] = sheet.contents(&guard).rules(&guard);
        walk_rules(rules, &guard, &mut probe);
    }
    probe
}

/// Method B: Lightweight `cssparser` pass over author `<style>` text to extract `@page` rules,
/// margin boxes, and fragmentation declarations (`break-inside`, `page-break-inside`, etc.)
/// that Stylo Servo-mode omits.
pub fn extract_via_cssparser(css_blocks: &[String]) -> ExtractedPagedCss {
    let mut out = ExtractedPagedCss {
        default_page: PageBoxSpec::default(),
        first_page: None,
        margin_boxes: Vec::new(),
        page_rule_count: 0,
        break_rules: Vec::new(),
    };

    for css in css_blocks {
        let mut parser = Parser::new(css);
        let mut top_parser = TopLevelCssParser {
            in_print_media: true,
            out: &mut out,
        };
        let mut iter = RuleBodyParser::new(&mut parser, &mut top_parser);
        while let Some(_res) = iter.next() {}
    }
    out
}

/// Match extracted CSS break rules and inline `style` attributes onto DOM nodes.
pub fn resolve_node_break_hints(
    doc: &BaseDocument,
    extracted: &ExtractedPagedCss,
) -> HashMap<NodeId, NodeBreakHints> {
    let mut map: HashMap<NodeId, NodeBreakHints> = HashMap::new();

    for rule in &extracted.break_rules {
        if let Ok(nodes) = doc.query_selector_all(&rule.selector) {
            for nid in nodes {
                let entry = map.entry(nid).or_default();
                if rule.hints.break_inside.is_some() {
                    entry.break_inside = rule.hints.break_inside;
                }
                if rule.hints.break_before.is_some() {
                    entry.break_before = rule.hints.break_before;
                }
                if rule.hints.break_after.is_some() {
                    entry.break_after = rule.hints.break_after;
                }
            }
        }
    }

    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && let Some(style_str) = el.attr(blitz_dom::local_name!("style"))
        {
            let hints = parse_inline_break_hints(style_str);
            if hints.break_inside.is_some()
                || hints.break_before.is_some()
                || hints.break_after.is_some()
            {
                let entry = map.entry(nid).or_default();
                if hints.break_inside.is_some() {
                    entry.break_inside = hints.break_inside;
                }
                if hints.break_before.is_some() {
                    entry.break_before = hints.break_before;
                }
                if hints.break_after.is_some() {
                    entry.break_after = hints.break_after;
                }
            }
        }
        stack.extend(node.children.iter().copied());
    }

    map
}

fn parse_inline_break_hints(style_str: &str) -> NodeBreakHints {
    let mut parser = Parser::new(style_str);
    let mut hints = NodeBreakHints::default();
    let mut decl_parser = BreakDeclParser;
    for res in RuleBodyParser::new(&mut parser, &mut decl_parser) {
        if let Ok((prop, val)) = res {
            apply_break_decl(&mut hints, &prop, val);
        }
    }
    hints
}

fn apply_break_decl(hints: &mut NodeBreakHints, prop: &str, val: BreakMode) {
    match prop {
        "break-inside" | "page-break-inside" => hints.break_inside = Some(val),
        "break-before" | "page-break-before" => hints.break_before = Some(val),
        "break-after" | "page-break-after" => hints.break_after = Some(val),
        _ => {}
    }
}

enum TopPrelude {
    Page { is_first: bool },
    Media { matches_print: bool },
    Layer,
    OtherBlock,
    StyleSelector(String),
}

struct TopLevelCssParser<'a> {
    in_print_media: bool,
    out: &'a mut ExtractedPagedCss,
}

impl<'i, 'a> AtRuleParser<'i> for TopLevelCssParser<'a> {
    type Prelude = TopPrelude;
    type AtRule = ();
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<Self::Prelude, ParseError<Self::Error>> {
        let lower = name.to_ascii_lowercase();
        if lower == "page" {
            let mut is_first = false;
            while let Ok(tok) = input.next() {
                if let Token::Ident(ident) = tok
                    && ident.eq_ignore_ascii_case("first")
                {
                    is_first = true;
                }
            }
            return Ok(TopPrelude::Page { is_first });
        }
        if lower == "media" {
            let mut tokens_txt = String::new();
            while let Ok(tok) = input.next() {
                tokens_txt.push_str(&tok.to_css_string());
                tokens_txt.push(' ');
            }
            let lower_q = tokens_txt.to_ascii_lowercase();
            let matches_print = if lower_q.trim().is_empty()
                || lower_q.contains("all")
                || lower_q.contains("print")
            {
                true
            } else {
                !lower_q.contains("screen")
            };
            return Ok(TopPrelude::Media { matches_print });
        }
        if lower == "layer" {
            while input.next().is_ok() {}
            return Ok(TopPrelude::Layer);
        }
        while input.next().is_ok() {}
        Ok(TopPrelude::OtherBlock)
    }

    fn parse_block<'t>(
        &mut self,
        prelude: Self::Prelude,
        _start: &cssparser::ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Self::AtRule, ParseError<Self::Error>> {
        match prelude {
            TopPrelude::Page { is_first } if self.in_print_media => {
                self.out.page_rule_count += 1;
                let base = if is_first {
                    self.out
                        .first_page
                        .clone()
                        .unwrap_or_else(|| self.out.default_page.clone())
                } else {
                    self.out.default_page.clone()
                };
                let mut page_parser = PageBodyParser {
                    spec: base,
                    margin_boxes: Vec::new(),
                    collect_margin_boxes: !is_first,
                };
                let mut iter = RuleBodyParser::new(input, &mut page_parser);
                while let Some(_res) = iter.next() {}
                if is_first {
                    self.out.first_page = Some(page_parser.spec);
                } else {
                    self.out.default_page = page_parser.spec;
                    self.out.margin_boxes.extend(page_parser.margin_boxes);
                }
            }
            TopPrelude::Media { matches_print } => {
                let mut nested = TopLevelCssParser {
                    in_print_media: self.in_print_media && matches_print,
                    out: self.out,
                };
                let mut iter = RuleBodyParser::new(input, &mut nested);
                while let Some(_res) = iter.next() {}
            }
            TopPrelude::Layer => {
                let mut nested = TopLevelCssParser {
                    in_print_media: self.in_print_media,
                    out: self.out,
                };
                let mut iter = RuleBodyParser::new(input, &mut nested);
                while let Some(_res) = iter.next() {}
            }
            _ => {
                while input.next().is_ok() {}
            }
        }
        Ok(())
    }
}

impl<'i, 'a> QualifiedRuleParser<'i> for TopLevelCssParser<'a> {
    type Prelude = TopPrelude;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i>,
    ) -> Result<Self::Prelude, ParseError<Self::Error>> {
        let start = input.position();
        while input.next().is_ok() {}
        let sel = input.slice_from(start).trim().to_string();
        Ok(TopPrelude::StyleSelector(sel))
    }

    fn parse_block<'t>(
        &mut self,
        prelude: Self::Prelude,
        _start: &cssparser::ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Self::QualifiedRule, ParseError<Self::Error>> {
        if !self.in_print_media {
            while input.next().is_ok() {}
            return Ok(());
        }
        if let TopPrelude::StyleSelector(selector) = prelude {
            let mut hints = NodeBreakHints::default();
            let mut decl_parser = BreakDeclParser;
            for res in RuleBodyParser::new(input, &mut decl_parser) {
                if let Ok((prop, val)) = res {
                    apply_break_decl(&mut hints, &prop, val);
                }
            }
            if hints.break_inside.is_some()
                || hints.break_before.is_some()
                || hints.break_after.is_some()
            {
                self.out.break_rules.push(BreakStyleRule { selector, hints });
            }
        }
        Ok(())
    }
}

impl<'i, 'a> DeclarationParser<'i> for TopLevelCssParser<'a> {
    type Declaration = ();
    type Error = ();
    fn parse_value<'t>(
        &mut self,
        _name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _decl_start: &cssparser::ParserState,
    ) -> Result<Self::Declaration, ParseError<Self::Error>> {
        while input.next().is_ok() {}
        Ok(())
    }
}

impl<'i, 'a> RuleBodyItemParser<'i, (), ()> for TopLevelCssParser<'a> {
    fn parse_qualified(&self) -> bool {
        true
    }
    fn parse_declarations(&self) -> bool {
        false
    }
}

struct PageBodyParser {
    spec: PageBoxSpec,
    margin_boxes: Vec<MarginBoxRule>,
    collect_margin_boxes: bool,
}

impl<'i> DeclarationParser<'i> for PageBodyParser {
    type Declaration = ();
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _decl_start: &cssparser::ParserState,
    ) -> Result<Self::Declaration, ParseError<Self::Error>> {
        let lower = name.to_ascii_lowercase();
        let raw_start = input.position();
        while input.next().is_ok() {}
        let raw = input.slice_from(raw_start).trim();

        match lower.as_str() {
            "size" => parse_page_size(raw, &mut self.spec),
            "margin" => parse_page_margin_shorthand(raw, &mut self.spec),
            "margin-top" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margin_top_px = v;
                }
            }
            "margin-right" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margin_right_px = v;
                }
            }
            "margin-bottom" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margin_bottom_px = v;
                }
            }
            "margin-left" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margin_left_px = v;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for PageBodyParser {
    type Prelude = String;
    type AtRule = ();
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<Self::Prelude, ParseError<Self::Error>> {
        while input.next().is_ok() {}
        Ok(name.to_ascii_lowercase())
    }

    fn parse_block<'t>(
        &mut self,
        area: Self::Prelude,
        _start: &cssparser::ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Self::AtRule, ParseError<Self::Error>> {
        let mut rule = MarginBoxRule {
            area,
            content_parts: Vec::new(),
            font_size_px: 11.0,
            color_css: None,
        };
        let mut decl_parser = MarginDeclParser { rule: &mut rule };
        let mut iter = RuleBodyParser::new(input, &mut decl_parser);
        while let Some(_res) = iter.next() {}
        if self.collect_margin_boxes && !rule.content_parts.is_empty() {
            self.margin_boxes.push(rule);
        }
        Ok(())
    }
}

impl<'i> QualifiedRuleParser<'i> for PageBodyParser {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for PageBodyParser {
    fn parse_qualified(&self) -> bool {
        false
    }
    fn parse_declarations(&self) -> bool {
        true
    }
}

struct MarginDeclParser<'a> {
    rule: &'a mut MarginBoxRule,
}

impl<'i, 'a> DeclarationParser<'i> for MarginDeclParser<'a> {
    type Declaration = ();
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _decl_start: &cssparser::ParserState,
    ) -> Result<Self::Declaration, ParseError<Self::Error>> {
        let lower = name.to_ascii_lowercase();
        let start = input.position();
        if lower == "content" {
            let mut parts = Vec::new();
            while let Ok(tok) = input.next() {
                match tok {
                    Token::QuotedString(s) => {
                        parts.push(MarginContentPart::Literal(s.to_string()));
                    }
                    Token::Function(fname) if fname.eq_ignore_ascii_case("counter") => {
                        let _ = input.parse_nested_block(|nested| {
                            while let Ok(t) = nested.next() {
                                if let Token::Ident(id) = t {
                                    if id.eq_ignore_ascii_case("page") {
                                        parts.push(MarginContentPart::CounterPage);
                                    } else if id.eq_ignore_ascii_case("pages") {
                                        parts.push(MarginContentPart::CounterPages);
                                    }
                                }
                            }
                            Ok::<_, ParseError<Self::Error>>(())
                        });
                    }
                    _ => {}
                }
            }
            self.rule.content_parts = parts;
            return Ok(());
        }

        while input.next().is_ok() {}
        let raw = input.slice_from(start).trim();
        match lower.as_str() {
            "font-size" => {
                if let Some(px) = parse_css_length_px(raw) {
                    self.rule.font_size_px = px;
                }
            }
            "color" => {
                self.rule.color_css = Some(raw.to_string());
            }
            _ => {}
        }
        Ok(())
    }
}

impl<'i, 'a> AtRuleParser<'i> for MarginDeclParser<'a> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i, 'a> QualifiedRuleParser<'i> for MarginDeclParser<'a> {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i, 'a> RuleBodyItemParser<'i, (), ()> for MarginDeclParser<'a> {
    fn parse_qualified(&self) -> bool {
        false
    }
    fn parse_declarations(&self) -> bool {
        true
    }
}

struct BreakDeclParser;

impl<'i> DeclarationParser<'i> for BreakDeclParser {
    type Declaration = (String, BreakMode);
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _decl_start: &cssparser::ParserState,
    ) -> Result<Self::Declaration, ParseError<Self::Error>> {
        let lower = name.to_ascii_lowercase();
        let start = input.position();
        while input.next().is_ok() {}
        let raw = input.slice_from(start).trim().to_ascii_lowercase();
        let val_token = raw.split_whitespace().next().unwrap_or("");
        let mode = match val_token {
            "avoid" | "avoid-page" => BreakMode::Avoid,
            "page" | "always" => BreakMode::Page,
            "auto" => BreakMode::Auto,
            _ => return Err(ParseError::custom(())),
        };
        if matches!(
            lower.as_str(),
            "break-inside"
                | "page-break-inside"
                | "break-before"
                | "page-break-before"
                | "break-after"
                | "page-break-after"
        ) {
            Ok((lower, mode))
        } else {
            Err(ParseError::custom(()))
        }
    }
}

impl<'i> AtRuleParser<'i> for BreakDeclParser {
    type Prelude = ();
    type AtRule = (String, BreakMode);
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for BreakDeclParser {
    type Prelude = ();
    type QualifiedRule = (String, BreakMode);
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (String, BreakMode), ()> for BreakDeclParser {
    fn parse_qualified(&self) -> bool {
        false
    }
    fn parse_declarations(&self) -> bool {
        true
    }
}

fn parse_page_size(raw: &str, spec: &mut PageBoxSpec) {
    let parts: Vec<String> = raw
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let mut landscape = false;
    let mut dims = Vec::new();
    let mut named: Option<(f32, f32)> = None;

    for p in &parts {
        match p.as_str() {
            "landscape" => landscape = true,
            "portrait" => landscape = false,
            "a3" => named = Some((297.0 * PX_PER_MM, 420.0 * PX_PER_MM)),
            "a4" => named = Some((210.0 * PX_PER_MM, 297.0 * PX_PER_MM)),
            "a5" => named = Some((148.0 * PX_PER_MM, 210.0 * PX_PER_MM)),
            "letter" => named = Some((8.5 * PX_PER_INCH, 11.0 * PX_PER_INCH)),
            "legal" => named = Some((8.5 * PX_PER_INCH, 14.0 * PX_PER_INCH)),
            _ => {
                if let Some(px) = parse_css_length_px(p) {
                    dims.push(px);
                }
            }
        }
    }

    let (mut w, mut h) = if dims.len() == 2 {
        (dims[0], dims[1])
    } else if dims.len() == 1 {
        (dims[0], dims[0])
    } else if let Some((nw, nh)) = named {
        (nw, nh)
    } else {
        (spec.width_px, spec.height_px)
    };

    if landscape && w < h {
        std::mem::swap(&mut w, &mut h);
    }
    spec.width_px = w;
    spec.height_px = h;
}

fn parse_page_margin_shorthand(raw: &str, spec: &mut PageBoxSpec) {
    let vals: Vec<f32> = raw
        .split_whitespace()
        .filter_map(parse_css_length_px)
        .collect();
    match vals.as_slice() {
        [a] => {
            spec.margin_top_px = *a;
            spec.margin_right_px = *a;
            spec.margin_bottom_px = *a;
            spec.margin_left_px = *a;
        }
        [v, h] => {
            spec.margin_top_px = *v;
            spec.margin_bottom_px = *v;
            spec.margin_right_px = *h;
            spec.margin_left_px = *h;
        }
        [t, h, b] => {
            spec.margin_top_px = *t;
            spec.margin_right_px = *h;
            spec.margin_left_px = *h;
            spec.margin_bottom_px = *b;
        }
        [t, r, b, l] => {
            spec.margin_top_px = *t;
            spec.margin_right_px = *r;
            spec.margin_bottom_px = *b;
            spec.margin_left_px = *l;
        }
        _ => {}
    }
}

pub fn parse_css_length_px(raw: &str) -> Option<f32> {
    let s = raw.trim().to_ascii_lowercase();
    let s = s.trim_end_matches("!important").trim();
    if s == "0" {
        return Some(0.0);
    }
    if let Some(v) = s.strip_suffix("mm") {
        return v.trim().parse::<f32>().ok().map(|n| n * PX_PER_MM);
    }
    if let Some(v) = s.strip_suffix("cm") {
        return v.trim().parse::<f32>().ok().map(|n| n * 10.0 * PX_PER_MM);
    }
    if let Some(v) = s.strip_suffix("in") {
        return v.trim().parse::<f32>().ok().map(|n| n * PX_PER_INCH);
    }
    if let Some(v) = s.strip_suffix("pt") {
        return v.trim().parse::<f32>().ok().map(|n| n * PX_PER_PT);
    }
    if let Some(v) = s.strip_suffix("px") {
        return v.trim().parse::<f32>().ok();
    }
    None
}
