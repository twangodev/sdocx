use base64::Engine as _;
use std::{fmt, marker::PhantomData};
use svg::{
    Node as SvgNode,
    node::{Value, element as svg_element},
};

mod font;
mod path;
mod values;
pub(super) use crate::theme::color_hex;
pub(super) use path::{BoundedContours, Data, ReplayPath, coordinate, polyline, polyline_is_point};
pub(super) use values::*;

pub(super) struct Node {
    element: svg_element::Element,
    valid: bool,
}
impl Node {
    fn new(element: impl Into<svg_element::Element>) -> Self {
        Self {
            element: element.into(),
            valid: true,
        }
    }
    fn attr(&mut self, name: &str, value: impl Into<Value>) {
        self.element.assign(name, value);
    }
    fn style(&mut self, name: &str, value: &str) {
        let mut declarations = self
            .element
            .get_attributes()
            .get("style")
            .map(|style| {
                style
                    .split(';')
                    .filter(|declaration| {
                        declaration
                            .split_once(':')
                            .is_some_and(|(property, _)| property != name)
                    })
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        declarations.push(format!("{name}:{value}"));
        self.attr("style", declarations.join(";"));
    }
    fn optional(&mut self, name: &str, value: Option<String>) {
        if let Some(value) = value {
            self.attr(name, value);
        } else {
            self.valid = false;
        }
    }
    fn number(
        &mut self,
        name: &str,
        value: impl Into<Numeric>,
        range: std::ops::RangeInclusive<f64>,
    ) {
        let value = value
            .into()
            .0
            .filter(|value| range.contains(&value.value()))
            .map(Number::text);
        self.optional(name, value);
    }
    fn append(&mut self, child: Node) {
        if child.valid {
            self.element.append(Inline(child.element));
        }
    }
}

pub(super) trait NodeAccess {
    fn node(&mut self) -> &mut Node;
}
pub(super) trait Container: Into<Node> {}
macro_rules! elements {
    ($($name:ident),*) => { $(
        pub(super) struct $name(Node);
        impl From<$name> for Node { fn from(value: $name) -> Self { value.0 } }
        impl NodeAccess for $name { fn node(&mut self) -> &mut Node { &mut self.0 } }
    )* };
}
elements!(
    Svg,
    Group,
    Definitions,
    ClipPath,
    LinearGradient,
    RadialGradient,
    SvgFilter,
    FilterOffset,
    FilterBlend,
    FilterRedByteMap,
    ColorMatrix,
    SvgMask,
    Stop,
    Path,
    Circle,
    Ellipse,
    Rectangle,
    Line,
    Polygon,
    Polyline,
    Image,
    Text,
    TSpan,
    Anchor,
    EmbeddedFont
);
elements!(Use);
macro_rules! constructors {
    ($($name:ident),*) => { $(impl $name { pub fn new() -> Self { Self(Node::new(svg_element::$name::new())) } })* };
}
constructors!(
    Group,
    Definitions,
    Path,
    Circle,
    Ellipse,
    Rectangle,
    Line,
    Polygon,
    Polyline
);
macro_rules! containers { ($($name:ident),*) => { $(impl Container for $name {})* }; }
containers!(
    Svg,
    Group,
    Definitions,
    ClipPath,
    LinearGradient,
    RadialGradient,
    SvgMask,
    Text,
    Anchor
);
macro_rules! children {
    ($($name:ident),*) => { $(impl $name {
        pub fn add(mut self, child: impl Into<Node>) -> Self { self.0.append(child.into()); self }
    })* };
}
children!(
    Svg,
    Group,
    Definitions,
    ClipPath,
    LinearGradient,
    RadialGradient,
    SvgFilter
);
children!(SvgMask);

pub(super) struct Scene {
    elements: Vec<Node>,
    paper_slots: std::collections::BTreeMap<usize, usize>,
    page_viewport: Option<super::viewport::Viewport>,
    next_id: usize,
    shared_definitions: std::collections::HashSet<String>,
    geometry_diagnostics: Vec<super::GeometryDiagnostic>,
    paint_diagnostics: Vec<super::PaintDiagnostic>,
    #[cfg(feature = "pdf")]
    native_paint: Option<NativePaint>,
}

#[cfg(feature = "pdf")]
#[derive(Default)]
struct NativePaint {
    text: super::text::native::NativeTextRegistry,
    ink: super::native_ink::NativeInkRegistry,
    error: Option<String>,
}

#[cfg(feature = "pdf")]
pub(super) struct FinishedRetainedScene {
    pub svg: String,
    pub text: super::text::native::NativeTextRegistry,
    pub ink: super::native_ink::NativeInkRegistry,
    pub text_error: Option<String>,
}

impl Scene {
    pub fn new(root: Svg) -> Self {
        Self {
            elements: vec![root.into()],
            paper_slots: Default::default(),
            page_viewport: None,
            next_id: 0,
            shared_definitions: std::collections::HashSet::new(),
            geometry_diagnostics: Vec::new(),
            paint_diagnostics: Vec::new(),
            #[cfg(feature = "pdf")]
            native_paint: None,
        }
    }
    pub fn for_page(width: u32, y: f64, height: u32) -> Self {
        let mut scene = Self::new(
            Svg::new()
                .view_box(ViewBox::new(0.0, y, f64::from(width), f64::from(height), 1))
                .width(width)
                .height(height),
        );
        scene.page_viewport = Some(super::viewport::Viewport::for_page(width, y, height));
        scene
    }
    pub fn intersects_page(&self, bounds: crate::BoundingBox) -> bool {
        self.page_viewport
            .is_none_or(|page| page.intersects(bounds))
    }
    #[cfg(feature = "pdf")]
    pub fn retain_native_paint(&mut self) {
        let error = self.native_paint.take().and_then(|paint| paint.error);
        self.native_paint = Some(NativePaint {
            error,
            ..NativePaint::default()
        });
    }
    pub fn retains_native_paint(&self) -> bool {
        #[cfg(feature = "pdf")]
        return self.native_paint.is_some();
        #[cfg(not(feature = "pdf"))]
        false
    }
    pub fn text_source(&mut self, draw: impl FnOnce(&mut Self)) {
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.enter_text_source();
        }
        draw(self);
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.leave_text_source();
        }
    }
    pub fn inline_text_object(&mut self, anchor: usize, draw: impl FnOnce(&mut Self)) {
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.enter_inline_object(anchor);
        }
        #[cfg(not(feature = "pdf"))]
        let _ = anchor;
        draw(self);
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.leave_inline_object();
        }
    }
    pub fn text_marker(&mut self, anchor: usize, draw: impl FnOnce(&mut Self)) {
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.enter_marker(anchor);
        }
        #[cfg(not(feature = "pdf"))]
        let _ = anchor;
        draw(self);
        #[cfg(feature = "pdf")]
        if let Some(paint) = &mut self.native_paint {
            paint.text.leave_marker();
        }
    }
    #[cfg(feature = "pdf")]
    fn native_paint_mut(&mut self) -> &mut NativePaint {
        self.native_paint.as_mut().expect("retained PDF scene")
    }
    #[cfg(feature = "pdf")]
    pub fn native_text(&mut self) -> &mut super::text::native::NativeTextRegistry {
        &mut self.native_paint_mut().text
    }
    #[cfg(feature = "pdf")]
    pub fn native_ink(&mut self) -> &mut super::native_ink::NativeInkRegistry {
        &mut self.native_paint_mut().ink
    }
    #[cfg(feature = "pdf")]
    pub fn reject_native_paint(&mut self, message: String) {
        self.native_paint_mut().error.get_or_insert(message);
    }
    pub fn push(&mut self, node: impl Into<Node>) {
        let node = node.into();
        if !node.valid {
            return;
        }
        if self.elements.len() == 1 {
            // Only serialized nodes enter Blob; release completed subtrees without retaining a page DOM.
            self.elements[0]
                .element
                .append(svg::node::Blob::new(node.element.to_string()));
        } else {
            self.elements.last_mut().unwrap().append(node);
        }
    }
    pub fn reserve_paper_detail(&mut self, placement: usize) {
        let root = &mut self.elements[0].element;
        self.paper_slots
            .insert(placement, root.get_children().len());
        root.append(svg_element::Group::new().set("data-pdf-detail", placement));
    }
    pub fn render_with_paper_detail(&mut self, images: Vec<(usize, Image)>) -> String {
        let children = self.elements[0].element.get_children_mut();
        for (placement, image) in images {
            if let Some(&slot) = self.paper_slots.get(&placement) {
                children[slot]
                    .get_children_mut()
                    .expect("paper group")
                    .push(Box::new(image.0.element));
            }
        }
        let output = self.finish();
        let children = self.elements[0].element.get_children_mut();
        for &slot in self.paper_slots.values() {
            children[slot]
                .get_children_mut()
                .expect("paper group")
                .clear();
        }
        output
    }
    pub(super) fn claim_shared_definition(&mut self, key: &'static str) -> bool {
        if self.shared_definitions.contains(key) {
            false
        } else {
            self.shared_definitions.insert(key.to_owned())
        }
    }
    pub(super) fn has_shared_definition_key(&self, key: &str) -> bool {
        self.shared_definitions.contains(key)
    }
    pub(super) fn claim_shared_definition_key(&mut self, key: String) -> bool {
        self.shared_definitions.insert(key)
    }
    pub fn report_geometry_issue(&mut self, issue: super::GeometryDiagnostic) {
        self.geometry_diagnostics.push(issue);
    }
    pub fn take_geometry_diagnostics(&mut self) -> Vec<super::GeometryDiagnostic> {
        std::mem::take(&mut self.geometry_diagnostics)
    }
    pub fn report_paint_issue(&mut self, issue: super::PaintDiagnostic) {
        self.paint_diagnostics.push(issue);
    }
    pub fn take_paint_diagnostics(&mut self) -> Vec<super::PaintDiagnostic> {
        std::mem::take(&mut self.paint_diagnostics)
    }
    pub fn scope(&mut self, element: impl Container, draw: impl FnOnce(&mut Self)) {
        let element = element.into();
        if element.valid {
            self.draw_in_container(element, draw);
        }
    }
    /// Keep a timeline position for a saved stroke that emits no paint.
    pub fn empty_replay_stroke(&mut self, replay_index: Option<usize>) {
        if let Some(index) = replay_index {
            self.push(Group::new().replay_stroke(StrokeIndex(index)));
        }
    }

    pub fn with_replay_stroke<R>(
        &mut self,
        replay_index: Option<usize>,
        draw: impl FnOnce(&mut Self, bool) -> R,
    ) -> R {
        match replay_index {
            Some(index) => {
                let group = Group::new().replay_stroke(StrokeIndex(index));
                self.draw_in_container(group.into(), |scene| draw(scene, true))
            }
            None => draw(self, false),
        }
    }
    fn draw_in_container<R>(&mut self, element: Node, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.elements.push(element);
        let result = draw(self);
        let element = self.elements.pop().unwrap();
        self.push(element);
        result
    }
    pub fn definition<K>(&mut self) -> Definition<K> {
        let id = self.next_id;
        self.next_id += 1;
        Definition {
            id,
            kind: PhantomData,
        }
    }
    #[cfg(feature = "pdf")]
    pub fn finish_retained(mut self) -> FinishedRetainedScene {
        let NativePaint {
            text,
            ink,
            error: text_error,
        } = self.native_paint.take().expect("retained PDF scene");
        let svg = self.finish();
        FinishedRetainedScene {
            svg,
            text,
            ink,
            text_error,
        }
    }

    pub fn finish(&self) -> String {
        assert_eq!(self.elements.len(), 1);
        if self.elements[0].valid {
            self.elements[0].element.to_string()
        } else {
            svg_element::SVG::new().to_string()
        }
    }
}

// Svg formatting whitespace must not enter preserved rich text and links.
#[derive(Clone, Debug)]
struct Inline<T>(T);
impl<T: SvgNode> fmt::Display for Inline<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}
impl<T: SvgNode> svg::node::NodeDefaultHash for Inline<T> {
    fn default_hash(&self, state: &mut std::collections::hash_map::DefaultHasher) {
        self.0.default_hash(state);
    }
}
impl<T: SvgNode + Clone> SvgNode for Inline<T> {
    fn get_name(&self) -> &str {
        self.0.get_name()
    }
    fn is_bare(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy)]
pub(super) enum Gradient {}
#[derive(Clone, Copy)]
pub(super) enum Mask {}
#[derive(Clone, Copy)]
pub(super) enum Clip {}
pub(super) enum Filter {}
#[derive(Clone, Copy)]
pub(super) enum FilterResult {}
#[derive(Clone, Copy)]
pub(super) enum ImageId {}

#[derive(Clone, Copy)]
pub(super) enum FilterInput {
    SourceGraphic,
    Result(Definition<FilterResult>),
}

impl FilterInput {
    fn text(self) -> String {
        match self {
            Self::SourceGraphic => "SourceGraphic".into(),
            Self::Result(result) => result.id(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Definition<K> {
    id: usize,
    kind: PhantomData<K>,
}
impl<K> Definition<K> {
    fn id(&self) -> String {
        format!("sdocx-def-{}", self.id)
    }
    pub(super) fn id_text(&self) -> String {
        self.id()
    }
    fn url(&self) -> String {
        format!("url(#{})", self.id())
    }
}

pub(super) trait FilterPrimitive: NodeAccess + Sized {
    fn result(mut self, result: &Definition<FilterResult>) -> Self {
        self.node().attr("result", result.id());
        self
    }

    fn region(
        mut self,
        x: impl Into<Numeric>,
        y: impl Into<Numeric>,
        width: impl Into<Numeric>,
        height: impl Into<Numeric>,
    ) -> Self {
        self.node().number("x", x, -f64::MAX..=f64::MAX);
        self.node().number("y", y, -f64::MAX..=f64::MAX);
        self.node()
            .number("width", width, f64::MIN_POSITIVE..=f64::MAX);
        self.node()
            .number("height", height, f64::MIN_POSITIVE..=f64::MAX);
        self
    }
}

impl FilterPrimitive for ColorMatrix {}
impl FilterPrimitive for FilterOffset {}
impl FilterPrimitive for FilterBlend {}
impl FilterPrimitive for FilterRedByteMap {}

pub(super) trait Styled: NodeAccess + Sized {
    fn fill(mut self, paint: impl Into<Option<Paint>>) -> Self {
        self.node().optional("fill", paint.into().map(Paint::text));
        self
    }
    fn mask_id(mut self, id: &str) -> Self {
        self.node().attr("mask", format!("url(#{id})"));
        self
    }
    fn stroke(mut self, paint: impl Into<Option<Paint>>) -> Self {
        self.node()
            .optional("stroke", paint.into().map(Paint::text));
        self
    }
    fn fill_opacity(mut self, value: impl Into<Numeric>) -> Self {
        self.node().number("fill-opacity", value, 0.0..=1.0);
        self
    }
    fn stroke_opacity(mut self, value: impl Into<Numeric>) -> Self {
        self.node().number("stroke-opacity", value, 0.0..=1.0);
        self
    }
    fn stroke_width(mut self, value: impl Into<Numeric>) -> Self {
        self.node().number("stroke-width", value, 0.0..=f64::MAX);
        self
    }
    fn stroke_dash(mut self, intervals: &[f32], phase: f32) -> Self {
        let values = intervals
            .iter()
            .map(|value| {
                Number::new(f64::from(*value))
                    .filter(|value| value.value() > 0.0)
                    .map(Number::text)
            })
            .collect::<Option<Vec<_>>>();
        self.node().optional(
            "stroke-dasharray",
            values
                .filter(|values| !values.is_empty() && values.len().is_multiple_of(2))
                .map(|values| Value::from(values).to_string()),
        );
        self.node()
            .number("stroke-dashoffset", phase, -f64::MAX..=f64::MAX);
        self
    }
    fn line_cap(mut self, cap: LineCap) -> Self {
        self.node().attr("stroke-linecap", cap.text());
        self
    }
    fn line_join(mut self, join: LineJoin) -> Self {
        self.node().attr("stroke-linejoin", join.text());
        self
    }
    fn transformed(mut self, transform: Transform) -> Self {
        self.node().optional("transform", transform.text());
        self
    }
    fn masked(mut self, id: &Definition<Mask>) -> Self {
        self.node().attr("mask", id.url());
        self
    }
    fn clipped(mut self, id: &Definition<Clip>) -> Self {
        self.node().attr("clip-path", id.url());
        self
    }
    fn replay_part(mut self, part: Option<ReplayPart>) -> Self {
        if let Some(ReplayPart(part)) = part {
            self.node().valid &= part > 0;
            self.node().attr("data-replay-part", part);
        }
        self
    }
}
macro_rules! styles { ($($name:ident),*) => { $(impl Styled for $name {})* }; }
styles!(
    Svg, Group, Path, Circle, Ellipse, Rectangle, Line, Polygon, Polyline, Image, Text, TSpan,
    Anchor, Use
);

macro_rules! numeric_attributes {
    ($($ty:ident { $($method:ident => ($name:literal, $min:expr)),* $(,)? })*) => { $(impl $ty { $(
        pub fn $method(mut self, value: impl Into<Numeric>) -> Self {
            self.0.number($name, value, $min..=f64::MAX); self
        }
    )* })* };
}
numeric_attributes! {
    Svg { x => ("x", -f64::MAX), y => ("y", -f64::MAX), width => ("width", 0.), height => ("height", 0.) }
    Rectangle { x => ("x", -f64::MAX), y => ("y", -f64::MAX), width => ("width", 0.), height => ("height", 0.), rx => ("rx", 0.), ry => ("ry", 0.) }
    Circle { cx => ("cx", -f64::MAX), cy => ("cy", -f64::MAX), r => ("r", 0.) }
    Ellipse { cx => ("cx", -f64::MAX), cy => ("cy", -f64::MAX), rx => ("rx", 0.), ry => ("ry", 0.) }
    Line { x1 => ("x1", -f64::MAX), y1 => ("y1", -f64::MAX), x2 => ("x2", -f64::MAX), y2 => ("y2", -f64::MAX) }
    Image { x => ("x", -f64::MAX), y => ("y", -f64::MAX), width => ("width", 0.), height => ("height", 0.) }
    Text { x => ("x", -f64::MAX), y => ("y", -f64::MAX) }
    TSpan { font_size => ("font-size", 0.) }
    SvgMask { x => ("x", -f64::MAX), y => ("y", -f64::MAX), width => ("width", 0.), height => ("height", 0.) }
    LinearGradient { x1 => ("x1", -f64::MAX), y1 => ("y1", -f64::MAX), x2 => ("x2", -f64::MAX), y2 => ("y2", -f64::MAX) }
    RadialGradient { cx => ("cx", -f64::MAX), cy => ("cy", -f64::MAX), r => ("r", 0.) }
}
impl Svg {
    pub fn new() -> Self {
        Self(Node::new(svg_element::SVG::new()))
    }
    pub fn view_box(mut self, bounds: ViewBox) -> Self {
        self.0.optional("viewBox", bounds.text());
        self
    }
    pub fn clipped_viewport(mut self) -> Self {
        self.0.attr("overflow", "hidden");
        self
    }
    pub fn preserve_aspect_none(mut self) -> Self {
        self.0.attr("preserveAspectRatio", "none");
        self
    }
}
impl Group {
    pub fn id(mut self, id: &str) -> Self {
        self.0.attr("id", id);
        self
    }
    pub fn linear_rgb(mut self) -> Self {
        self.0.attr("color-interpolation", "linearRGB");
        self
    }
    #[cfg(feature = "pdf")]
    pub fn native_ink_id(mut self, id: super::native_ink::NativeInkId) -> Self {
        self.0.attr("id", id.svg_id());
        self
    }
    pub fn blend(mut self, mode: Blend) -> Self {
        self.0.style("mix-blend-mode", mode.text());
        self
    }
    pub fn isolated(mut self) -> Self {
        self.0.style("isolation", "isolate");
        self
    }
    pub fn flow(mut self) -> Self {
        self.0.attr("data-sdocx-flow", "true");
        self
    }
    pub fn object(mut self, kind: ObjectKind) -> Self {
        self.0.attr("data-sdocx-object", kind.text());
        self
    }
    pub fn replay_stroke(mut self, index: StrokeIndex) -> Self {
        self.0.attr("data-replay-stroke", index.0);
        self
    }
    /// Show these incremental marks only before their replacement is visible.
    /// A standalone SVG starts in the completed state.
    pub fn replay_until(mut self, replacement: ReplayPart) -> Self {
        self.0.attr("data-replay-until", replacement.0);
        self.0.style("display", "none");
        self.replay_part(Some(ReplayPart(1)))
    }
    pub fn filtered(mut self, id: &Definition<Filter>) -> Self {
        self.0.attr("filter", id.url());
        self
    }
    pub fn opacity(mut self, value: impl Into<Numeric>) -> Self {
        self.0.number("opacity", value, 0.0..=1.0);
        self
    }
}
impl Rectangle {
    /// Leave coverage to the paint field instead of antialiasing its quad boundary.
    pub fn crisp_edges(mut self) -> Self {
        self.0.attr("shape-rendering", "crispEdges");
        self
    }
}
impl Path {
    #[cfg(feature = "pdf")]
    pub(super) fn even_odd_fill(mut self) -> Self {
        self.0.attr("fill-rule", "evenodd");
        self
    }
    /// Hide decorative vector paths from the SVG accessibility tree.
    pub(in crate::render) fn aria_hidden(mut self) -> Self {
        self.0.attr("aria-hidden", "true");
        self
    }

    /// Request the SVG crisp-edges rasterization hint for mesh boundaries.
    pub fn crisp_edges(mut self) -> Self {
        self.0.attr("shape-rendering", "crispEdges");
        self
    }
    pub fn even_odd_clip(mut self) -> Self {
        self.0.attr("clip-rule", "evenodd");
        self
    }
    pub fn template(mut self, kind: PageTemplate) -> Self {
        self.0.attr("data-page-template", kind.text());
        self
    }
    pub fn dotted(mut self, pitch: impl Into<Numeric>) -> Self {
        let pitch = pitch
            .into()
            .0
            .filter(|n| n.value() > 0.)
            .map(|n| svg::node::Value::from((0, n.text())).to_string());
        self.0.optional("stroke-dasharray", pitch);
        self
    }
}
impl Polygon {
    pub fn points_unrounded(mut self, points: &[(f64, f64)]) -> Self {
        let pairs = points
            .iter()
            .map(|(x, y)| Some((Number::new(*x)?.text(), Number::new(*y)?.text())))
            .collect::<Option<Vec<_>>>();
        self.0
            .optional("points", pairs.map(|pairs| Value::from(pairs).to_string()));
        self
    }
}
pub(crate) fn embed_data_uri(prefix: &str, mime: &str, data: &[u8], suffix: &str) -> String {
    let encoded_len = base64::encoded_len(data.len(), true).expect("base64 length overflow");
    let mut output = String::with_capacity(
        prefix.len() + "data:;base64,".len() + mime.len() + encoded_len + suffix.len(),
    );
    output.push_str(prefix);
    output.push_str("data:");
    output.push_str(mime);
    output.push_str(";base64,");
    base64::engine::general_purpose::STANDARD.encode_string(data, &mut output);
    output.push_str(suffix);
    output
}

impl Image {
    pub fn embedded(data: &[u8], mime: &str) -> Self {
        let mut node = Node::new(svg_element::Image::new());
        node.attr("href", embed_data_uri("", mime, data, ""));
        Self(node)
    }
    pub fn stretched(mut self) -> Self {
        self.0.attr("preserveAspectRatio", "none");
        self
    }
    pub fn id(mut self, id: &str) -> Self {
        self.0.attr("id", id);
        self
    }
    pub fn pixelated(mut self) -> Self {
        // `pixelated` is a CSS value, not an SVG presentation-attribute value.
        // usvg ignores it as an attribute and otherwise uses bicubic sampling.
        self.0.attr("image-rendering", "optimizeSpeed");
        self.0.style("image-rendering", "pixelated");
        self
    }
}
impl Use {
    pub fn href(id: &str) -> Self {
        let mut node = Node::new(svg_element::Use::new());
        node.attr("href", format!("#{id}"));
        Self(node)
    }

    pub fn image(id: &Definition<ImageId>) -> Self {
        Self::href(&id.id())
    }
}
impl Text {
    pub fn new(content: &str) -> Self {
        Self(Node::new(svg_element::Text::new(content)))
    }
    pub fn family(mut self, family: FontFamily<'_>) -> Self {
        self.0.attr("font-family", family.text());
        self
    }
    pub fn anchor(mut self, anchor: TextAnchor) -> Self {
        self.0.attr("text-anchor", anchor.text());
        self
    }
    pub fn preserve_space(mut self) -> Self {
        self.0.attr("xml:space", "preserve");
        self
    }
    #[cfg(feature = "pdf")]
    pub fn native_id(mut self, id: super::text::native::NativeTextId) -> Self {
        self.0.attr("id", id.svg_id());
        self
    }
}
impl TSpan {
    pub fn new(content: &str) -> Self {
        Self(Node::new(svg_element::TSpan::new(content)))
    }
    pub fn x_positions(mut self, positions: &[f64], places: usize) -> Self {
        if !positions.is_empty() {
            let positions = positions
                .iter()
                .map(|position| decimal(*position, places).map(Number::text))
                .collect::<Option<Vec<_>>>();
            self.0.optional(
                "x",
                positions.map(|positions| Value::from(positions).to_string()),
            );
        }
        self
    }
    pub fn x_coordinates(mut self, positions: &[f64]) -> Self {
        if !positions.is_empty() {
            let positions = positions
                .iter()
                .map(|position| Number::new(*position).map(Number::text))
                .collect::<Option<Vec<_>>>();
            self.0.optional(
                "x",
                positions.map(|positions| Value::from(positions).to_string()),
            );
        }
        self
    }
    pub fn y(mut self, position: impl Into<Numeric>) -> Self {
        self.0.optional("y", position.into().0.map(Number::text));
        self
    }
    pub fn family(mut self, family: FontFamily<'_>) -> Self {
        self.0.attr("font-family", family.text());
        self
    }
    pub fn bold(mut self) -> Self {
        self.0.attr("font-weight", "bold");
        self
    }
    pub fn italic(mut self) -> Self {
        self.0.attr("font-style", "italic");
        self
    }
    pub fn font_face(mut self, weight: fontdb::Weight, style: fontdb::Style) -> Self {
        self.0.attr("font-weight", weight.0);
        self.0.attr(
            "font-style",
            match style {
                fontdb::Style::Normal => "normal",
                fontdb::Style::Italic => "italic",
                fontdb::Style::Oblique => "oblique",
            },
        );
        self
    }
    pub fn font_style(mut self, style: fontdb::Style) -> Self {
        self.0.attr(
            "font-style",
            match style {
                fontdb::Style::Normal => "normal",
                fontdb::Style::Italic => "italic",
                fontdb::Style::Oblique => "oblique",
            },
        );
        self
    }
    pub fn font_synthesis(mut self, synthesis: crate::fonts::FontSynthesis) -> Self {
        if synthesis.bold {
            self = self.bold();
        }
        if synthesis.skew_x() != 0.0 {
            self = self.italic();
        }
        self
    }
    pub fn decoration(mut self, decoration: TextDecoration) -> Self {
        self.0.attr("text-decoration", decoration.text());
        self
    }
    pub fn stroke_under_fill(mut self) -> Self {
        self.0.attr("paint-order", "stroke fill");
        self
    }
}

impl EmbeddedFont {
    pub fn new(
        family: &str,
        weight: u16,
        style: fontdb::Style,
        data: &[u8],
        index: u32,
    ) -> Result<Self, rustybuzz::ttf_parser::FaceParsingError> {
        let data = font::standalone_face(data, index)?;
        let (mime, format) = if data.starts_with(b"OTTO") {
            ("font/otf", "opentype")
        } else {
            ("font/ttf", "truetype")
        };
        let mut name = String::new();
        cssparser::serialize_string(family, &mut name).expect("writing a CSS string");
        let slant = match style {
            fontdb::Style::Normal => "normal",
            fontdb::Style::Italic => "italic",
            fontdb::Style::Oblique => "oblique",
        };
        let mut stylesheet = svg_element::Style::new(format!(
            "@font-face{{font-family:{name};font-weight:{weight};font-style:{slant};src:url(\""
        ));
        let data_uri = embed_data_uri("", mime, &data, "");
        stylesheet.append(Inline(svg::node::Blob::new(data_uri)));
        stylesheet.append(svg::node::Text::new(format!("\") format(\"{format}\")}}")));
        Ok(Self(Node::new(stylesheet)))
    }
}
impl Anchor {
    pub fn new(target: &str) -> Self {
        Self(Node::new(svg_element::Anchor::new().set("href", target)))
    }
}
impl ClipPath {
    pub fn new(id: &Definition<Clip>) -> Self {
        Self(Node::new(svg_element::ClipPath::new().set("id", id.id())))
    }
}
impl LinearGradient {
    pub fn new(id: &Definition<Gradient>) -> Self {
        Self(Node::new(
            svg_element::LinearGradient::new()
                .set("id", id.id())
                .set("gradientUnits", "userSpaceOnUse"),
        ))
    }
}
impl RadialGradient {
    pub fn new(id: &Definition<Gradient>) -> Self {
        Self(Node::new(
            svg_element::RadialGradient::new()
                .set("id", id.id())
                .set("gradientUnits", "userSpaceOnUse"),
        ))
    }
    pub fn object_bounding_box(id: &Definition<Gradient>) -> Self {
        Self(Node::new(
            svg_element::RadialGradient::new()
                .set("id", id.id())
                .set("gradientUnits", "objectBoundingBox"),
        ))
    }
}
macro_rules! gradient_transforms {
    ($($name:ident),*) => { $(impl $name {
        pub fn transformed(mut self, transform: Transform) -> Self {
            self.0.optional("gradientTransform", transform.text());
            self
        }
    })* };
}
gradient_transforms!(LinearGradient, RadialGradient);
impl SvgMask {
    pub fn alpha(id: &str, x: f64, y: f64, width: f64, height: f64) -> Self {
        let mut node = Node::new(
            svg_element::Mask::new()
                .set("id", id)
                .set("maskUnits", "userSpaceOnUse")
                .set("style", "mask-type:alpha"),
        );
        node.number("x", x, -f64::MAX..=f64::MAX);
        node.number("y", y, -f64::MAX..=f64::MAX);
        node.number("width", width, f64::MIN_POSITIVE..=f64::MAX);
        node.number("height", height, f64::MIN_POSITIVE..=f64::MAX);
        Self(node)
    }
    pub fn luminance(id: &Definition<Mask>) -> Self {
        Self(Node::new(
            svg_element::Mask::new()
                .set("id", id.id())
                .set("maskUnits", "userSpaceOnUse")
                .set("style", "mask-type:luminance"),
        ))
    }
    pub fn luminance_object_bounding_box(id: &Definition<Mask>) -> Self {
        Self(Node::new(
            svg_element::Mask::new()
                .set("id", id.id())
                .set("maskUnits", "objectBoundingBox")
                .set("maskContentUnits", "objectBoundingBox")
                .set("style", "mask-type:luminance"),
        ))
    }
}
impl SvgFilter {
    pub fn new(id: &Definition<Filter>) -> Self {
        Self(Node::new(
            svg_element::Filter::new()
                .set("id", id.id())
                .set("filterUnits", "userSpaceOnUse")
                .set("primitiveUnits", "userSpaceOnUse")
                .set("color-interpolation-filters", "sRGB"),
        ))
    }
    pub fn region(
        mut self,
        x: impl Into<Numeric>,
        y: impl Into<Numeric>,
        width: impl Into<Numeric>,
        height: impl Into<Numeric>,
    ) -> Self {
        self.0.number("x", x, -f64::MAX..=f64::MAX);
        self.0.number("y", y, -f64::MAX..=f64::MAX);
        self.0.number("width", width, f64::MIN_POSITIVE..=f64::MAX);
        self.0
            .number("height", height, f64::MIN_POSITIVE..=f64::MAX);
        self
    }
}
impl ColorMatrix {
    pub(super) fn color_with_red_as_alpha(color: crate::Color) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(|value| f64::from(value) / 255.);
        #[rustfmt::skip]
        let values = [
            0., 0., 0., 0., r,
            0., 0., 0., 0., g,
            0., 0., 0., 0., b,
            1., 0., 0., 0., 0.,
        ];
        Self::matrix(values)
    }

    pub fn matrix(values: [f64; 20]) -> Self {
        let values = values
            .into_iter()
            .map(|value| Number::new(value).map(Number::text))
            .collect::<Option<Vec<_>>>();
        let mut node = Node::new(svg_element::FilterEffectColorMatrix::new());
        node.attr("in", "SourceGraphic");
        node.attr("type", "matrix");
        node.optional(
            "values",
            values.map(|values| Value::from(values).to_string()),
        );
        Self(node)
    }

    pub fn input(mut self, input: FilterInput) -> Self {
        self.node().attr("in", input.text());
        self
    }
}

impl FilterOffset {
    pub fn new(dx: impl Into<Numeric>, dy: impl Into<Numeric>) -> Self {
        let mut node = Node::new(svg_element::FilterEffectOffset::new());
        node.attr("in", "SourceGraphic");
        node.number("dx", dx, -f64::MAX..=f64::MAX);
        node.number("dy", dy, -f64::MAX..=f64::MAX);
        Self(node)
    }

    pub fn input(mut self, input: FilterInput) -> Self {
        self.node().attr("in", input.text());
        self
    }
}

impl FilterBlend {
    pub fn lighten(input1: FilterInput, input2: FilterInput) -> Self {
        let mut node = Node::new(svg_element::FilterEffectBlend::new());
        node.attr("in", input1.text());
        node.attr("in2", input2.text());
        node.attr("mode", "lighten");
        Self(node)
    }
}

impl FilterRedByteMap {
    /// Map the red channel through a discrete 8-bit lookup table.
    ///
    /// The other component-transfer functions are omitted and therefore use
    /// the SVG identity function. Each output entry is represented as the
    /// corresponding normalized byte value.
    pub fn new(input: FilterInput, table: &[u8; 256]) -> Self {
        let values = table
            .iter()
            .map(|byte| {
                Number::new(f64::from(*byte) / 255.0)
                    .expect("normalized byte values are finite")
                    .text()
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut node =
            Node::new(svg_element::FilterEffectComponentTransfer::new().set("in", input.text()));
        node.append(Node::new(
            svg_element::FilterEffectFunctionR::new()
                .set("type", "discrete")
                .set("tableValues", values),
        ));
        Self(node)
    }
}
impl Stop {
    pub fn new(offset: impl Into<Numeric>, color: impl Into<Option<ColorValue>>) -> Self {
        let mut node = Node::new(svg_element::Stop::new());
        node.number("offset", offset, 0.0..=1.0);
        node.optional("stop-color", color.into().map(ColorValue::text));
        Self(node)
    }
    pub fn opacity(mut self, value: impl Into<Numeric>) -> Self {
        self.0.number("stop-opacity", value, 0.0..=1.0);
        self
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod text_position_tests {
    use super::*;

    #[test]
    fn positioned_text_serializes_finite_coordinates_and_keeps_source_text() {
        let source = "  A&é🙂 ";
        let mut scene = Scene::new(Svg::new());
        scene.scope(Text::new("").preserve_space(), |scene| {
            scene.push(TSpan::new(source).x_positions(&[-12.345, 0.0, 1000.125], 3));
        });
        let output = scene.finish();
        let xml = roxmltree::Document::parse(&output).unwrap();
        let span = xml
            .descendants()
            .find(|node| node.has_tag_name("tspan"))
            .unwrap();
        let positions = svgtypes::NumberListParser::from(span.attribute("x").unwrap())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(positions, [-12.345, 0.0, 1000.125]);
        assert_eq!(span.text(), Some(source));
    }

    #[test]
    fn invalid_coordinate_lists_are_rejected_as_a_whole() {
        for position in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut scene = Scene::new(Svg::new());
            scene.scope(Text::new(""), |scene| {
                scene.push(TSpan::new("invalid").x_positions(&[0.0, position, 1.0], 3));
                scene.push(TSpan::new("invalid").x_coordinates(&[0.0, position, 1.0]));
                scene.push(TSpan::new("retained"));
            });
            let output = scene.finish();
            let xml = roxmltree::Document::parse(&output).unwrap();
            let spans = xml
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .collect::<Vec<_>>();
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].text(), Some("retained"));
        }
        assert!(!TSpan::new("invalid").x_positions(&[1.0], 17).0.valid);
    }

    #[test]
    fn empty_coordinate_lists_leave_text_unpositioned() {
        let mut scene = Scene::new(Svg::new());
        scene.scope(Text::new(""), |scene| {
            scene.push(TSpan::new("retained").x_positions(&[], 3));
        });
        let output = scene.finish();
        let xml = roxmltree::Document::parse(&output).unwrap();
        let span = xml
            .descendants()
            .find(|node| node.has_tag_name("tspan"))
            .unwrap();
        assert_eq!(span.attribute("x"), None);
        assert_eq!(span.text(), Some("retained"));
    }
}
