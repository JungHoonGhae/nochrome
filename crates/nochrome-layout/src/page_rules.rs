use std::collections::HashMap;

use blitz_dom::{BaseDocument, NodeId, local_name};
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, QualifiedRuleParser,
    RuleBodyItemParser, RuleBodyParser, ToCss as _, Token,
};
use nochrome_ir::{
    BorderEdges, BorderStyleKind, BreakMode, ColorRgba, CounterStyle, EdgeInsetsPx, MarginBoxRule,
    MarginContentPart, MarginTextAlign, MarginVerticalAlign, NodeBreakHints, PX_PER_INCH,
    PX_PER_MM, PX_PER_PT, PageBoxSpec, PageRuleSet,
};

use crate::color::parse_css_color_simple;

/// Options controlling how CSS `@page` rules merge with caller-supplied defaults.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageCssInput {
    pub default_width_px: f32,
    pub default_height_px: f32,
    pub default_margins_px: [f32; 4],
    pub prefer_css_page_size: bool,
    pub explicit_margins: bool,
    pub media_is_print: bool,
}

#[derive(Debug, Clone, Default)]
struct PartialPageOverride {
    size_px: Option<(f32, f32)>,
    landscape_only: bool,
    margins_px: [Option<f32>; 4],
}

impl PartialPageOverride {
    fn apply_to(&self, base: &PageBoxSpec, input: &PageCssInput) -> PageBoxSpec {
        let mut out = base.clone();
        if input.prefer_css_page_size {
            if let Some((w, h)) = self.size_px {
                out.width_px = w;
                out.height_px = h;
            } else if self.landscape_only && out.width_px < out.height_px {
                std::mem::swap(&mut out.width_px, &mut out.height_px);
            }
        }

        if input.prefer_css_page_size || !input.explicit_margins {
            if let Some(t) = self.margins_px[0] {
                out.margin_top_px = t;
            }
            if let Some(r) = self.margins_px[1] {
                out.margin_right_px = r;
            }
            if let Some(b) = self.margins_px[2] {
                out.margin_bottom_px = b;
            }
            if let Some(l) = self.margins_px[3] {
                out.margin_left_px = l;
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BreakStyleRule {
    pub selector: String,
    pub hints: NodeBreakHints,
}

#[derive(Debug, Clone)]
pub(crate) struct ExtractedPagedCss {
    pub page_rules: PageRuleSet,
    pub break_rules: Vec<BreakStyleRule>,
}

/// Runs the `cssparser` pre-pass over author `<style>` and linked CSS strings to extract
/// `@page`, margin boxes, and fragmentation rules omitted by Stylo in Servo mode.
pub(crate) fn extract_via_cssparser(
    css_blocks: &[String],
    input: &PageCssInput,
) -> ExtractedPagedCss {
    let mut default_override = PartialPageOverride::default();
    let mut first_override: Option<PartialPageOverride> = None;
    let mut margin_boxes = Vec::new();
    let mut first_page_margin_boxes = Vec::new();
    let mut page_rule_count = 0usize;
    let mut break_rules = Vec::new();

    for css in css_blocks {
        let mut parser = Parser::new(css);
        let mut top_parser = TopLevelCssParser {
            in_matching_media: true,
            media_is_print: input.media_is_print,
            default_override: &mut default_override,
            first_override: &mut first_override,
            margin_boxes: &mut margin_boxes,
            first_page_margin_boxes: &mut first_page_margin_boxes,
            page_rule_count: &mut page_rule_count,
            break_rules: &mut break_rules,
        };
        let iter = RuleBodyParser::new(&mut parser, &mut top_parser);
        for _res in iter {}
    }

    let base_default = PageBoxSpec {
        width_px: input.default_width_px,
        height_px: input.default_height_px,
        margin_top_px: input.default_margins_px[0],
        margin_right_px: input.default_margins_px[1],
        margin_bottom_px: input.default_margins_px[2],
        margin_left_px: input.default_margins_px[3],
    };

    let mut default_page = default_override.apply_to(&base_default, input);
    default_page.snap_margins();
    let first_page = first_override.map(|ovr| {
        let mut p = ovr.apply_to(&default_page, input);
        p.snap_margins();
        p
    });

    ExtractedPagedCss {
        page_rules: PageRuleSet {
            default_page,
            first_page,
            margin_boxes,
            first_page_margin_boxes,
            page_rule_count,
        },
        break_rules,
    }
}

/// Matches extracted CSS break rules and inline `style="..."` fragmentation attributes onto DOM nodes.
pub(crate) fn resolve_node_break_hints(
    doc: &BaseDocument,
    extracted: &ExtractedPagedCss,
) -> HashMap<NodeId, NodeBreakHints> {
    let mut map: HashMap<NodeId, NodeBreakHints> = HashMap::new();

    for rule in &extracted.break_rules {
        if let Ok(nodes) = doc.query_selector_all(&rule.selector) {
            for nid in nodes {
                merge_break_hints(map.entry(nid).or_default(), rule.hints);
            }
        }
    }

    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && let Some(style_str) = el.attr(local_name!("style"))
        {
            let hints = parse_inline_break_hints(style_str);
            if hints.break_inside.is_some()
                || hints.break_before.is_some()
                || hints.break_after.is_some()
            {
                merge_break_hints(map.entry(nid).or_default(), hints);
            }
        }
        stack.extend(node.children.iter().copied());
    }

    map
}

fn merge_break_hints(target: &mut NodeBreakHints, src: NodeBreakHints) {
    if src.break_inside.is_some() {
        target.break_inside = src.break_inside;
    }
    if src.break_before.is_some() {
        target.break_before = src.break_before;
    }
    if src.break_after.is_some() {
        target.break_after = src.break_after;
    }
}

fn parse_inline_break_hints(style_str: &str) -> NodeBreakHints {
    let mut parser = Parser::new(style_str);
    let mut hints = NodeBreakHints::default();
    let mut decl_parser = BreakDeclParser;
    for (prop, val) in RuleBodyParser::new(&mut parser, &mut decl_parser).flatten() {
        apply_break_decl(&mut hints, &prop, val);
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
    Media { matches: bool },
    Layer,
    OtherBlock,
    StyleSelector(String),
}

struct TopLevelCssParser<'a> {
    in_matching_media: bool,
    media_is_print: bool,
    default_override: &'a mut PartialPageOverride,
    first_override: &'a mut Option<PartialPageOverride>,
    margin_boxes: &'a mut Vec<MarginBoxRule>,
    first_page_margin_boxes: &'a mut Vec<MarginBoxRule>,
    page_rule_count: &'a mut usize,
    break_rules: &'a mut Vec<BreakStyleRule>,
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
            let matches = if lower_q.trim().is_empty() || lower_q.contains("all") {
                true
            } else if self.media_is_print {
                lower_q.contains("print") || !lower_q.contains("screen")
            } else {
                lower_q.contains("screen") || !lower_q.contains("print")
            };
            return Ok(TopPrelude::Media { matches });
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
            TopPrelude::Page { is_first } if self.in_matching_media => {
                *self.page_rule_count += 1;
                let base = if is_first {
                    self.first_override.clone().unwrap_or_default()
                } else {
                    self.default_override.clone()
                };
                let mut page_parser = PageBodyParser {
                    spec: base,
                    margin_boxes: Vec::new(),
                };
                let iter = RuleBodyParser::new(input, &mut page_parser);
                for _res in iter {}
                if is_first {
                    *self.first_override = Some(page_parser.spec);
                    merge_margin_box_rules(self.first_page_margin_boxes, page_parser.margin_boxes);
                } else {
                    *self.default_override = page_parser.spec;
                    merge_margin_box_rules(self.margin_boxes, page_parser.margin_boxes);
                }
            }
            TopPrelude::Media { matches } => {
                let mut nested = TopLevelCssParser {
                    in_matching_media: self.in_matching_media && matches,
                    media_is_print: self.media_is_print,
                    default_override: self.default_override,
                    first_override: self.first_override,
                    margin_boxes: self.margin_boxes,
                    first_page_margin_boxes: self.first_page_margin_boxes,
                    page_rule_count: self.page_rule_count,
                    break_rules: self.break_rules,
                };
                let iter = RuleBodyParser::new(input, &mut nested);
                for _res in iter {}
            }
            TopPrelude::Layer => {
                let mut nested = TopLevelCssParser {
                    in_matching_media: self.in_matching_media,
                    media_is_print: self.media_is_print,
                    default_override: self.default_override,
                    first_override: self.first_override,
                    margin_boxes: self.margin_boxes,
                    first_page_margin_boxes: self.first_page_margin_boxes,
                    page_rule_count: self.page_rule_count,
                    break_rules: self.break_rules,
                };
                let iter = RuleBodyParser::new(input, &mut nested);
                for _res in iter {}
            }
            _ => while input.next().is_ok() {},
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
        if !self.in_matching_media {
            while input.next().is_ok() {}
            return Ok(());
        }
        if let TopPrelude::StyleSelector(selector) = prelude {
            let mut hints = NodeBreakHints::default();
            let mut decl_parser = BreakDeclParser;
            for (prop, val) in RuleBodyParser::new(input, &mut decl_parser).flatten() {
                apply_break_decl(&mut hints, &prop, val);
            }
            if hints.break_inside.is_some()
                || hints.break_before.is_some()
                || hints.break_after.is_some()
            {
                self.break_rules.push(BreakStyleRule { selector, hints });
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

fn merge_margin_box_rules(dest: &mut Vec<MarginBoxRule>, incoming: Vec<MarginBoxRule>) {
    for rule in incoming {
        dest.retain(|existing| existing.area != rule.area);
        dest.push(rule);
    }
}

fn is_primary_margin_area(area: &str) -> bool {
    matches!(
        area,
        "top-left" | "top-center" | "top-right" | "bottom-left" | "bottom-center" | "bottom-right"
    )
}

struct PageBodyParser {
    spec: PartialPageOverride,
    margin_boxes: Vec<MarginBoxRule>,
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
                    self.spec.margins_px[0] = Some(v);
                }
            }
            "margin-right" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margins_px[1] = Some(v);
                }
            }
            "margin-bottom" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margins_px[2] = Some(v);
                }
            }
            "margin-left" => {
                if let Some(v) = parse_css_length_px(raw) {
                    self.spec.margins_px[3] = Some(v);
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
        if !is_primary_margin_area(&area) {
            while input.next().is_ok() {}
            return Ok(());
        }
        let mut parsed = ParsedMarginBox {
            has_explicit_content: false,
            rule: MarginBoxRule {
                area,
                ..MarginBoxRule::default()
            },
        };
        let mut decl_parser = MarginDeclParser {
            parsed: &mut parsed,
        };
        let iter = RuleBodyParser::new(input, &mut decl_parser);
        for _res in iter {}
        if parsed.has_explicit_content {
            self.margin_boxes.push(parsed.rule);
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

struct ParsedMarginBox {
    has_explicit_content: bool,
    rule: MarginBoxRule,
}

struct MarginDeclParser<'a> {
    parsed: &'a mut ParsedMarginBox,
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
            let mut saw_none = false;
            let mut saw_token = false;
            while let Ok(tok) = input.next() {
                match tok {
                    Token::Ident(id)
                        if id.eq_ignore_ascii_case("none") || id.eq_ignore_ascii_case("normal") =>
                    {
                        saw_none = true;
                        saw_token = true;
                    }
                    Token::QuotedString(s) => {
                        saw_token = true;
                        parts.push(MarginContentPart::Literal(s.to_string()));
                    }
                    Token::Function(fname) if fname.eq_ignore_ascii_case("counter") => {
                        saw_token = true;
                        let _ = input.parse_nested_block(|nested| {
                            let mut counter_name: Option<String> = None;
                            let mut counter_style = CounterStyle::Decimal;
                            while let Ok(t) = nested.next() {
                                if let Token::Ident(id) = t {
                                    if counter_name.is_none() {
                                        counter_name = Some(id.to_ascii_lowercase());
                                    } else {
                                        counter_style = match id.to_ascii_lowercase().as_str() {
                                            "lower-roman" => CounterStyle::LowerRoman,
                                            "upper-roman" => CounterStyle::UpperRoman,
                                            "lower-alpha" | "lower-latin" => {
                                                CounterStyle::LowerAlpha
                                            }
                                            "upper-alpha" | "upper-latin" => {
                                                CounterStyle::UpperAlpha
                                            }
                                            _ => CounterStyle::Decimal,
                                        };
                                    }
                                }
                            }
                            match counter_name.as_deref() {
                                Some("page") => {
                                    if counter_style == CounterStyle::Decimal {
                                        parts.push(MarginContentPart::CounterPage);
                                    } else {
                                        parts.push(MarginContentPart::CounterPageFormatted(
                                            counter_style,
                                        ));
                                    }
                                }
                                Some("pages") => {
                                    if counter_style == CounterStyle::Decimal {
                                        parts.push(MarginContentPart::CounterPages);
                                    } else {
                                        parts.push(MarginContentPart::CounterPagesFormatted(
                                            counter_style,
                                        ));
                                    }
                                }
                                _ => {}
                            }
                            Ok::<_, ParseError<Self::Error>>(())
                        });
                    }
                    _ => {}
                }
            }
            if saw_none {
                self.parsed.has_explicit_content = true;
                self.parsed.rule.suppress = true;
                self.parsed.rule.content_parts.clear();
            } else if saw_token {
                self.parsed.has_explicit_content = true;
                self.parsed.rule.suppress = false;
                self.parsed.rule.content_parts = parts;
            }
            return Ok(());
        }

        while input.next().is_ok() {}
        let raw = input.slice_from(start).trim();
        let raw_clean = raw.strip_suffix("!important").unwrap_or(raw).trim();
        let rule = &mut self.parsed.rule;
        match lower.as_str() {
            "font-family" => {
                rule.font_families = parse_font_family_list(raw_clean);
            }
            "font-size" => {
                if let Some(px) = parse_css_length_px_with_em(raw_clean, 16.0) {
                    rule.font_size_px = px.max(1.0);
                }
            }
            "font-weight" => {
                if let Some(w) = parse_font_weight(raw_clean) {
                    rule.font_weight = w;
                }
            }
            "font-style" => {
                let l = raw_clean.to_ascii_lowercase();
                rule.italic = l.starts_with("italic") || l.starts_with("oblique");
            }
            "color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.color = c;
                }
            }
            "text-align" => {
                rule.text_align = match raw_clean.to_ascii_lowercase().as_str() {
                    "left" | "start" => Some(MarginTextAlign::Left),
                    "center" => Some(MarginTextAlign::Center),
                    "right" | "end" => Some(MarginTextAlign::Right),
                    _ => rule.text_align,
                };
            }
            "vertical-align" => {
                rule.vertical_align = match raw_clean.to_ascii_lowercase().as_str() {
                    "top" => MarginVerticalAlign::Top,
                    "bottom" => MarginVerticalAlign::Bottom,
                    _ => MarginVerticalAlign::Middle,
                };
            }
            "padding" => parse_padding_shorthand(raw_clean, &mut rule.padding),
            "padding-top" => {
                if let Some(v) = parse_css_length_px_with_em(raw_clean, rule.font_size_px) {
                    rule.padding.top = v.max(0.0);
                }
            }
            "padding-right" => {
                if let Some(v) = parse_css_length_px_with_em(raw_clean, rule.font_size_px) {
                    rule.padding.right = v.max(0.0);
                }
            }
            "padding-bottom" => {
                if let Some(v) = parse_css_length_px_with_em(raw_clean, rule.font_size_px) {
                    rule.padding.bottom = v.max(0.0);
                }
            }
            "padding-left" => {
                if let Some(v) = parse_css_length_px_with_em(raw_clean, rule.font_size_px) {
                    rule.padding.left = v.max(0.0);
                }
            }
            "background-color" | "background" => {
                if let Some(c) = parse_background_color_from_shorthand(raw_clean) {
                    rule.bg_color = c;
                }
            }
            "border" => {
                if let Some((w, c)) = parse_border_shorthand(raw_clean) {
                    rule.borders = BorderEdges::solid_all(w, c);
                }
            }
            "border-top" => {
                if let Some((w, c)) = parse_border_shorthand(raw_clean) {
                    rule.borders.top_w = w;
                    rule.borders.top_style = BorderStyleKind::Solid;
                    rule.borders.top_color = c;
                }
            }
            "border-right" => {
                if let Some((w, c)) = parse_border_shorthand(raw_clean) {
                    rule.borders.right_w = w;
                    rule.borders.right_style = BorderStyleKind::Solid;
                    rule.borders.right_color = c;
                }
            }
            "border-bottom" => {
                if let Some((w, c)) = parse_border_shorthand(raw_clean) {
                    rule.borders.bottom_w = w;
                    rule.borders.bottom_style = BorderStyleKind::Solid;
                    rule.borders.bottom_color = c;
                }
            }
            "border-left" => {
                if let Some((w, c)) = parse_border_shorthand(raw_clean) {
                    rule.borders.left_w = w;
                    rule.borders.left_style = BorderStyleKind::Solid;
                    rule.borders.left_color = c;
                }
            }
            "border-width" => {
                if let Some(w) = parse_css_length_px(raw_clean) {
                    let w = w.max(0.0);
                    rule.borders.top_w = w;
                    rule.borders.right_w = w;
                    rule.borders.bottom_w = w;
                    rule.borders.left_w = w;
                    rule.borders.top_style = BorderStyleKind::Solid;
                    rule.borders.right_style = BorderStyleKind::Solid;
                    rule.borders.bottom_style = BorderStyleKind::Solid;
                    rule.borders.left_style = BorderStyleKind::Solid;
                }
            }
            "border-color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.borders.top_color = c;
                    rule.borders.right_color = c;
                    rule.borders.bottom_color = c;
                    rule.borders.left_color = c;
                }
            }
            "border-top-width" => {
                if let Some(w) = parse_css_length_px(raw_clean) {
                    rule.borders.top_w = w.max(0.0);
                    rule.borders.top_style = BorderStyleKind::Solid;
                }
            }
            "border-right-width" => {
                if let Some(w) = parse_css_length_px(raw_clean) {
                    rule.borders.right_w = w.max(0.0);
                    rule.borders.right_style = BorderStyleKind::Solid;
                }
            }
            "border-bottom-width" => {
                if let Some(w) = parse_css_length_px(raw_clean) {
                    rule.borders.bottom_w = w.max(0.0);
                    rule.borders.bottom_style = BorderStyleKind::Solid;
                }
            }
            "border-left-width" => {
                if let Some(w) = parse_css_length_px(raw_clean) {
                    rule.borders.left_w = w.max(0.0);
                    rule.borders.left_style = BorderStyleKind::Solid;
                }
            }
            "border-top-color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.borders.top_color = c;
                }
            }
            "border-right-color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.borders.right_color = c;
                }
            }
            "border-bottom-color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.borders.bottom_color = c;
                }
            }
            "border-left-color" => {
                if let Some(c) = parse_css_color_simple(raw_clean) {
                    rule.borders.left_color = c;
                }
            }
            "border-top-style"
                if matches!(raw_clean.to_ascii_lowercase().as_str(), "none" | "hidden") =>
            {
                rule.borders.top_w = 0.0;
                rule.borders.top_style = BorderStyleKind::None;
            }
            "border-right-style"
                if matches!(raw_clean.to_ascii_lowercase().as_str(), "none" | "hidden") =>
            {
                rule.borders.right_w = 0.0;
                rule.borders.right_style = BorderStyleKind::None;
            }
            "border-bottom-style"
                if matches!(raw_clean.to_ascii_lowercase().as_str(), "none" | "hidden") =>
            {
                rule.borders.bottom_w = 0.0;
                rule.borders.bottom_style = BorderStyleKind::None;
            }
            "border-left-style"
                if matches!(raw_clean.to_ascii_lowercase().as_str(), "none" | "hidden") =>
            {
                rule.borders.left_w = 0.0;
                rule.borders.left_style = BorderStyleKind::None;
            }
            _ => {}
        }
        Ok(())
    }
}

fn parse_font_family_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|part| {
            let trimmed = part.trim();
            trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    trimmed
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })
                .unwrap_or(trimmed)
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_font_weight(raw: &str) -> Option<u16> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "normal" => Some(400),
        "bold" => Some(700),
        _ => lower
            .parse::<f32>()
            .ok()
            .map(|n| n.clamp(1.0, 1000.0).round() as u16),
    }
}

fn parse_css_length_px_with_em(raw: &str, em_base_px: f32) -> Option<f32> {
    if let Some(px) = parse_css_length_px(raw) {
        return Some(px);
    }
    let s = raw.trim().to_ascii_lowercase();
    let s = s.trim_end_matches("!important").trim();
    if let Some(v) = s.strip_suffix("rem") {
        return v.trim().parse::<f32>().ok().map(|n| n * 16.0);
    }
    if let Some(v) = s.strip_suffix("em") {
        return v.trim().parse::<f32>().ok().map(|n| n * em_base_px);
    }
    None
}

fn parse_padding_shorthand(raw: &str, padding: &mut EdgeInsetsPx) {
    let vals: Vec<f32> = raw
        .split_whitespace()
        .filter_map(parse_css_length_px)
        .map(|v| v.max(0.0))
        .collect();
    match vals.as_slice() {
        [a] => {
            padding.top = *a;
            padding.right = *a;
            padding.bottom = *a;
            padding.left = *a;
        }
        [v, h] => {
            padding.top = *v;
            padding.right = *h;
            padding.bottom = *v;
            padding.left = *h;
        }
        [t, h, b] => {
            padding.top = *t;
            padding.right = *h;
            padding.bottom = *b;
            padding.left = *h;
        }
        [t, r, b, l] => {
            padding.top = *t;
            padding.right = *r;
            padding.bottom = *b;
            padding.left = *l;
        }
        _ => {}
    }
}

fn split_css_top_level_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn parse_background_color_from_shorthand(raw: &str) -> Option<ColorRgba> {
    if let Some(direct) = parse_css_color_simple(raw) {
        return Some(direct);
    }
    for tok in split_css_top_level_tokens(raw) {
        if let Some(c) = parse_css_color_simple(&tok) {
            return Some(c);
        }
    }
    None
}

fn parse_border_shorthand(raw: &str) -> Option<(f32, ColorRgba)> {
    let tokens = split_css_top_level_tokens(raw);
    if tokens.is_empty() {
        return None;
    }
    let mut width: Option<f32> = None;
    let mut color = ColorRgba::BLACK;
    let mut is_none = false;

    for tok in tokens {
        let lower = tok.to_ascii_lowercase();
        match lower.as_str() {
            "none" | "hidden" => is_none = true,
            "thin" => width = Some(1.0),
            "medium" => width = Some(3.0),
            "thick" => width = Some(5.0),
            "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {}
            _ => {
                if let Some(px) = parse_css_length_px(&tok) {
                    width = Some(px.max(0.0));
                } else if let Some(c) = parse_css_color_simple(&tok) {
                    color = c;
                }
            }
        }
    }

    if is_none {
        return Some((0.0, ColorRgba::TRANSPARENT));
    }
    Some((width.unwrap_or(1.0), color))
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

fn parse_page_size(raw: &str, spec: &mut PartialPageOverride) {
    let parts: Vec<String> = raw
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let mut landscape = false;
    let mut portrait = false;
    let mut dims = Vec::new();
    let mut named: Option<(f32, f32)> = None;

    for p in &parts {
        match p.as_str() {
            "landscape" => {
                landscape = true;
                portrait = false;
            }
            "portrait" => {
                portrait = true;
                landscape = false;
            }
            "a3" => named = Some((297.0 * PX_PER_MM, 420.0 * PX_PER_MM)),
            "a4" => named = Some((210.0 * PX_PER_MM, 297.0 * PX_PER_MM)),
            "a5" => named = Some((148.0 * PX_PER_MM, 210.0 * PX_PER_MM)),
            "b4" => named = Some((250.0 * PX_PER_MM, 353.0 * PX_PER_MM)),
            "b5" => named = Some((176.0 * PX_PER_MM, 250.0 * PX_PER_MM)),
            "letter" => named = Some((8.5 * PX_PER_INCH, 11.0 * PX_PER_INCH)),
            "legal" => named = Some((8.5 * PX_PER_INCH, 14.0 * PX_PER_INCH)),
            "tabloid" => named = Some((11.0 * PX_PER_INCH, 17.0 * PX_PER_INCH)),
            "ledger" => named = Some((17.0 * PX_PER_INCH, 11.0 * PX_PER_INCH)),
            _ => {
                if let Some(px) = parse_css_length_px(p) {
                    dims.push(px);
                }
            }
        }
    }

    let resolved = if dims.len() == 2 {
        Some((dims[0], dims[1]))
    } else if dims.len() == 1 {
        Some((dims[0], dims[0]))
    } else {
        named
    };

    if let Some((mut w, mut h)) = resolved {
        if (landscape && w < h) || (portrait && w > h) {
            std::mem::swap(&mut w, &mut h);
        }
        spec.size_px = Some((w, h));
        spec.landscape_only = false;
    } else if landscape {
        spec.landscape_only = true;
    }
}

fn parse_page_margin_shorthand(raw: &str, spec: &mut PartialPageOverride) {
    let vals: Vec<f32> = raw
        .split_whitespace()
        .filter_map(parse_css_length_px)
        .collect();
    match vals.as_slice() {
        [a] => {
            spec.margins_px = [Some(*a); 4];
        }
        [v, h] => {
            spec.margins_px = [Some(*v), Some(*h), Some(*v), Some(*h)];
        }
        [t, h, b] => {
            spec.margins_px = [Some(*t), Some(*h), Some(*b), Some(*h)];
        }
        [t, r, b, l] => {
            spec.margins_px = [Some(*t), Some(*r), Some(*b), Some(*l)];
        }
        _ => {}
    }
}

/// Parses a CSS length literal (`0`, `mm`, `cm`, `in`, `pt`, `px`) into CSS pixels (96 DPI).
pub(crate) fn parse_css_length_px(raw: &str) -> Option<f32> {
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
