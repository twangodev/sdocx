use crate::{ObjectRenderLayer, Page, PageElement, Stroke};

/// An object at its stored position within a page or container.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PageObject {
    pub render_layer: ObjectRenderLayer,
    pub source_offset: Option<usize>,
    pub content: PageObjectContent,
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PageObjectContent {
    Stroke(Stroke),
    Element(PageElement),
    Container(Vec<PageObject>),
    /// Content promoted to the page root after flattening a non-container parent.
    Descendant(Box<PageObjectContent>),
}

impl From<Stroke> for PageObject {
    fn from(stroke: Stroke) -> Self {
        Self {
            render_layer: ObjectRenderLayer::Base,
            source_offset: None,
            content: PageObjectContent::Stroke(stroke),
        }
    }
}

impl From<PageElement> for PageObject {
    fn from(element: PageElement) -> Self {
        Self {
            render_layer: ObjectRenderLayer::Base,
            source_offset: None,
            content: PageObjectContent::Element(element),
        }
    }
}

impl Page {
    pub fn strokes(&self) -> impl Iterator<Item = &Stroke> {
        ObjectIter::new(self.objects.iter()).filter_map(|entry| entry.object.content.as_stroke())
    }

    pub fn strokes_mut(&mut self) -> impl Iterator<Item = &mut Stroke> {
        ContentIterMut::new(&mut self.objects).filter_map(|content| match content {
            PageObjectContent::Stroke(stroke) => Some(stroke),
            _ => None,
        })
    }

    pub fn elements(&self) -> impl Iterator<Item = &PageElement> {
        ObjectIter::new(self.objects.iter()).filter_map(|entry| match entry.object.content.leaf() {
            PageObjectContent::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut PageElement> {
        ContentIterMut::new(&mut self.objects).filter_map(|content| match content {
            PageObjectContent::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn clear_strokes(&mut self) {
        retain_content(&mut self.objects, |content| {
            !matches!(content, PageObjectContent::Stroke(_))
        });
    }

    pub fn clear_elements(&mut self) {
        retain_content(&mut self.objects, |content| {
            !matches!(content, PageObjectContent::Element(_))
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectPlacement {
    Native,
    Promoted,
}

impl ObjectPlacement {
    pub(crate) fn for_object(self, object: &PageObject) -> Self {
        match object.content {
            PageObjectContent::Descendant(_) => Self::Promoted,
            _ => self,
        }
    }
}

struct ContextualObject<'a> {
    object: &'a PageObject,
    placement: ObjectPlacement,
}

#[cfg(feature = "render")]
impl<'a> ContextualObject<'a> {
    fn stroke(self) -> Option<(&'a PageObject, &'a Stroke, ObjectPlacement)> {
        Some((
            self.object,
            self.object.content.as_stroke()?,
            self.placement,
        ))
    }
}

#[cfg(feature = "render")]
impl Page {
    /// Accepted objects in paint order, including selected container parents.
    pub fn composed_objects(&self) -> impl Iterator<Item = &PageObject> {
        self.composed_in_paint_order().map(|entry| entry.object)
    }

    /// Accepted objects in paint order with inherited native-geometry
    /// admission, including container parents and non-stroke objects. This
    /// permits callers to interleave their own handling of mixed page content.
    pub fn composed_objects_with_context(&self) -> Vec<(&PageObject, bool)> {
        self.composed_in_paint_order()
            .map(|entry| (entry.object, entry.placement == ObjectPlacement::Native))
            .collect()
    }

    /// Strokes accepted by root composition, in stored traversal order.
    pub fn composed_strokes(&self) -> impl Iterator<Item = (&PageObject, &Stroke)> {
        self.stored_strokes()
            .map(|(object, stroke, _)| (object, stroke))
    }

    /// Strokes accepted by root composition with the renderer's inherited
    /// native-geometry admission state. A promoted descendant disables native
    /// geometry for its entire subtree, including descendants inside a
    /// container.
    pub fn composed_strokes_with_context(&self) -> Vec<(&PageObject, &Stroke, bool)> {
        self.stored_strokes()
            .map(|(object, stroke, placement)| {
                (object, stroke, placement == ObjectPlacement::Native)
            })
            .collect()
    }

    /// Accepted strokes in composition paint order, with the renderer's
    /// inherited native-geometry admission state. This traversal omits
    /// non-stroke objects; use `composed_objects_with_context` when those objects must be
    /// interleaved with strokes. Its indices differ from stored traversal order.
    pub fn composed_strokes_in_paint_order_with_context(
        &self,
    ) -> Vec<(&PageObject, &Stroke, bool)> {
        self.composed_in_paint_order()
            .filter_map(ContextualObject::stroke)
            .map(|(object, stroke, placement)| {
                (object, stroke, placement == ObjectPlacement::Native)
            })
            .collect()
    }

    pub(crate) fn stored_strokes(
        &self,
    ) -> impl Iterator<Item = (&PageObject, &Stroke, ObjectPlacement)> {
        ObjectIter::new(
            self.objects
                .iter()
                .filter(|root| root.render_pass().is_some()),
        )
        .filter_map(ContextualObject::stroke)
    }

    fn composed_in_paint_order(&self) -> impl Iterator<Item = ContextualObject<'_>> {
        use crate::model::composition::RenderPass;
        let roots = [RenderPass::Base, RenderPass::Top, RenderPass::Masking]
            .into_iter()
            .flat_map(|pass| {
                self.objects
                    .iter()
                    .filter(move |root| root.render_pass() == Some(pass))
            });
        ObjectIter::new(roots)
    }
}

#[cfg(feature = "render")]
impl PageObject {
    pub(crate) fn stroke_count(&self) -> usize {
        ObjectIter::new(std::iter::once(self))
            .filter_map(ContextualObject::stroke)
            .count()
    }
}

fn retain_content(
    objects: &mut Vec<PageObject>,
    retain: impl Copy + Fn(&PageObjectContent) -> bool,
) {
    objects.retain_mut(|object| match object.content.leaf_mut() {
        PageObjectContent::Container(children) => {
            retain_content(children, retain);
            true
        }
        content => retain(content),
    });
}

impl PageObjectContent {
    /// Return the stroke held by this object, including a promoted descendant.
    /// Container children are visited separately by page object iterators.
    pub fn as_stroke(&self) -> Option<&Stroke> {
        match self.leaf() {
            Self::Stroke(stroke) => Some(stroke),
            _ => None,
        }
    }

    pub(crate) fn leaf(&self) -> &Self {
        match self {
            Self::Descendant(content) => content.leaf(),
            content => content,
        }
    }

    fn leaf_mut(&mut self) -> &mut Self {
        match self {
            Self::Descendant(content) => content.leaf_mut(),
            content => content,
        }
    }

    fn children(&self) -> Option<&[PageObject]> {
        match self.leaf() {
            Self::Container(children) => Some(children),
            _ => None,
        }
    }
}

struct ObjectIter<'a, Roots> {
    roots: Roots,
    children: Vec<(std::slice::Iter<'a, PageObject>, ObjectPlacement)>,
}

impl<'a, Roots> ObjectIter<'a, Roots> {
    fn new(roots: Roots) -> Self {
        Self {
            roots,
            children: Vec::new(),
        }
    }
}

impl<'a, Roots: Iterator<Item = &'a PageObject>> Iterator for ObjectIter<'a, Roots> {
    type Item = ContextualObject<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (object, placement) = loop {
            let Some((children, parent)) = self.children.last_mut() else {
                break (self.roots.next()?, ObjectPlacement::Native);
            };
            if let Some(object) = children.next() {
                break (object, *parent);
            }
            self.children.pop();
        };
        let entry = ContextualObject {
            object,
            placement: placement.for_object(object),
        };
        if let Some(children) = object.content.children()
            && !children.is_empty()
        {
            self.children.push((children.iter(), entry.placement));
        }
        Some(entry)
    }
}

struct ContentIterMut<'a> {
    stack: Vec<std::slice::IterMut<'a, PageObject>>,
}

impl<'a> ContentIterMut<'a> {
    fn new(objects: &'a mut [PageObject]) -> Self {
        Self {
            stack: vec![objects.iter_mut()],
        }
    }
}

impl<'a> Iterator for ContentIterMut<'a> {
    type Item = &'a mut PageObjectContent;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(objects) = self.stack.last_mut() {
            if let Some(object) = objects.next() {
                match object.content.leaf_mut() {
                    PageObjectContent::Container(children) => self.stack.push(children.iter_mut()),
                    content => return Some(content),
                }
            } else {
                self.stack.pop();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_with_flattened_image() -> Page {
        let child = PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: Some(12),
            content: PageObjectContent::Element(PageElement::Image {
                bbox: crate::BoundingBox::default(),
                media_index: 3,
            }),
        };
        Page {
            uuid: "flattened-child".into(),
            width: 100,
            height: 100,
            content_bbox: crate::BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![PageObject {
                render_layer: child.render_layer,
                source_offset: child.source_offset,
                content: PageObjectContent::Descendant(Box::new(child.content)),
            }],
        }
    }

    fn empty_stroke() -> Stroke {
        Stroke {
            rendering: None,
            bbox: crate::BoundingBox::default(),
            points: Vec::new(),
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 1.0,
        }
    }

    #[cfg(feature = "render")]
    #[test]
    fn composed_stroke_context_inherits_promoted_descendant_admission() {
        let make_stroke = |x| {
            let mut stroke = empty_stroke();
            stroke.points.push(crate::Point { x, y: 0.0 });
            stroke
        };
        let object = |content| PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: None,
            content,
        };
        let page = Page {
            uuid: "context-provenance".into(),
            width: 100,
            height: 100,
            content_bbox: crate::BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![object(PageObjectContent::Container(vec![
                object(PageObjectContent::Stroke(make_stroke(1.0))),
                object(PageObjectContent::Descendant(Box::new(
                    PageObjectContent::Container(vec![object(PageObjectContent::Stroke(
                        make_stroke(2.0),
                    ))]),
                ))),
            ]))],
        };
        let contextual = page.composed_strokes_with_context();
        assert_eq!(
            contextual
                .iter()
                .map(|(_, stroke, native_allowed)| { (stroke.points[0].x, *native_allowed) })
                .collect::<Vec<_>>(),
            [(1.0, true), (2.0, false)]
        );
        assert_eq!(
            page.composed_objects_with_context()
                .into_iter()
                .filter_map(|(object, allowed)| object
                    .content
                    .as_stroke()
                    .map(|stroke| (stroke.points[0].x, allowed)))
                .collect::<Vec<_>>(),
            [(1.0, true), (2.0, false)]
        );

        let mut mixed = page;
        mixed.objects = [
            (ObjectRenderLayer::Top, 3.0),
            (ObjectRenderLayer::Base, 1.0),
            (ObjectRenderLayer::Masking, 2.0),
        ]
        .into_iter()
        .map(|(render_layer, x)| PageObject {
            render_layer,
            source_offset: None,
            content: PageObjectContent::Stroke(make_stroke(x)),
        })
        .collect();
        mixed
            .objects
            .push(object(PageObjectContent::Descendant(Box::new(
                PageObjectContent::Container(vec![object(PageObjectContent::Stroke(make_stroke(
                    4.0,
                )))]),
            ))));
        mixed.objects.push(PageObject {
            render_layer: ObjectRenderLayer::Other(9),
            source_offset: None,
            content: PageObjectContent::Stroke(make_stroke(5.0)),
        });
        assert_eq!(
            mixed
                .composed_objects()
                .filter_map(|object| object.content.as_stroke())
                .map(|stroke| stroke.points[0].x)
                .collect::<Vec<_>>(),
            [1.0, 4.0, 3.0, 2.0]
        );
        assert_eq!(
            mixed
                .composed_strokes_with_context()
                .iter()
                .map(|(_, stroke, _)| stroke.points[0].x)
                .collect::<Vec<_>>(),
            mixed
                .composed_strokes()
                .map(|(_, stroke)| stroke.points[0].x)
                .collect::<Vec<_>>(),
            "contextual metadata must retain stored-order replay stroke indices"
        );
        assert_eq!(
            mixed
                .composed_strokes_in_paint_order_with_context()
                .iter()
                .map(|(_, stroke, native_allowed)| (stroke.points[0].x, *native_allowed))
                .collect::<Vec<_>>(),
            [(1.0, true), (4.0, false), (3.0, true), (2.0, true)]
        );
        assert_eq!(
            mixed
                .composed_objects_with_context()
                .into_iter()
                .filter_map(|(object, allowed)| object
                    .content
                    .as_stroke()
                    .map(|stroke| (stroke.points[0].x, allowed)))
                .collect::<Vec<_>>(),
            [(1.0, true), (4.0, false), (3.0, true), (2.0, true)]
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn replay_strokes_keep_stored_order_and_inherit_promoted_geometry() {
        use crate::{InkSupport, Point, StrokeProperties, StrokeRendering, StrokeStyle};

        let mut stroke = empty_stroke();
        stroke.points = vec![
            Point { x: 0., y: 0. },
            Point { x: 10., y: 0. },
            Point { x: 20., y: 0. },
            Point { x: 30., y: 10. },
        ];
        stroke.pen_width = 10.;
        stroke.rendering = Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                pen_size: Some(10.),
                ..Default::default()
            },
        });
        let top = PageObject {
            render_layer: ObjectRenderLayer::Top,
            source_offset: Some(10),
            content: PageObjectContent::Stroke(stroke.clone()),
        };
        let child = PageObject {
            source_offset: Some(20),
            ..PageObject::from(stroke)
        };
        let promoted = PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: None,
            content: PageObjectContent::Descendant(Box::new(PageObjectContent::Container(vec![
                child,
            ]))),
        };
        let mut page = page_with_flattened_image();
        page.objects.extend([top, promoted]);

        let mut replay = page.replay_strokes(false);
        let top = replay.next().unwrap();
        assert!(std::ptr::eq(top.object, &page.objects[1]));
        assert!(std::ptr::eq(
            top.stroke,
            page.objects[1].content.as_stroke().unwrap()
        ));
        assert_eq!(top.geometry.support, InkSupport::Reconstructed);
        assert!(top.geometry.ordered_disk_replay.is_some());

        let descendant = replay.next().unwrap();
        assert_eq!(descendant.object.source_offset, Some(20));
        assert_eq!(descendant.geometry.support, InkSupport::Approximate);
        assert!(descendant.geometry.ordered_disk_replay.is_none());
        assert!(std::ptr::eq(
            descendant.geometry.points.as_ref(),
            descendant.stroke.points.as_slice()
        ));
        assert!(replay.next().is_none());
    }

    #[test]
    fn flattened_descendants_remain_visible_to_page_element_apis() {
        let mut page = page_with_flattened_image();
        assert!(matches!(
            page.elements().next(),
            Some(PageElement::Image { media_index: 3, .. })
        ));
        let PageElement::Image { bbox, .. } = page.elements_mut().next().unwrap() else {
            panic!("flattened image was hidden from mutable traversal");
        };
        bbox.x_min = 8.0;
        let PageElement::Image { bbox, .. } = page.elements().next().unwrap() else {
            panic!("flattened element changed kind");
        };
        assert_eq!(bbox.x_min, 8.0);

        page.clear_elements();
        assert_eq!(page.elements().count(), 0);
        assert!(page.objects.is_empty());
    }

    #[test]
    fn nested_flattened_descendants_remain_visible_to_mutable_traversal() {
        let mut page = page_with_flattened_image();
        page.objects[0].content = PageObjectContent::Descendant(Box::new(
            PageObjectContent::Descendant(Box::new(page.objects[0].content.clone())),
        ));
        page.objects.push(PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: Some(20),
            content: PageObjectContent::Descendant(Box::new(PageObjectContent::Descendant(
                Box::new(PageObjectContent::Container(vec![PageObject {
                    render_layer: ObjectRenderLayer::Base,
                    source_offset: Some(21),
                    content: PageObjectContent::Descendant(Box::new(PageObjectContent::Stroke(
                        empty_stroke(),
                    ))),
                }])),
            ))),
        });

        assert_eq!(page.elements().count(), 1);
        assert_eq!(page.strokes().count(), 1);
        assert!(page.objects[1].content.as_stroke().is_none());
        let PageObjectContent::Descendant(container) = &page.objects[1].content else {
            unreachable!()
        };
        let PageObjectContent::Descendant(container) = &**container else {
            unreachable!()
        };
        let PageObjectContent::Container(children) = &**container else {
            unreachable!()
        };
        assert!(children[0].content.as_stroke().is_some());
        #[cfg(feature = "render")]
        assert_eq!(page.objects[1].stroke_count(), 1);
        page.strokes_mut().next().unwrap().pen_width = 4.0;
        assert_eq!(page.strokes().next().unwrap().pen_width, 4.0);

        page.clear_elements();
        assert_eq!(page.elements().count(), 0);
        assert_eq!(page.strokes().count(), 1);
        page.clear_strokes();
        assert_eq!(page.strokes().count(), 0);
    }

    #[cfg(feature = "render")]
    #[test]
    fn scene_stroke_planning_order_matches_rendered_passes_and_nested_admission() {
        use crate::{
            BoundingBox, Color, Document, RenderOptions, layout_document, render_document_svg,
            render_layout_page_replay_svg,
        };

        fn object(red: u8, layer: ObjectRenderLayer) -> PageObject {
            PageObject {
                render_layer: layer,
                source_offset: Some(usize::from(red)),
                content: PageObjectContent::Stroke(Stroke {
                    points: vec![
                        crate::Point { x: 10., y: 10. },
                        crate::Point { x: 30., y: 10. },
                    ],
                    pressures: vec![0.5; 2],
                    tilts: vec![0.; 2],
                    orientations: vec![0.; 2],
                    timestamps: vec![0, 1],
                    color: Some(Color { r: red, g: 0, b: 0 }),
                    pen_width: 2.,
                    rendering: None,
                    bbox: BoundingBox::default(),
                }),
            }
        }
        let boundary = PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: Some(0x18),
            content: PageObjectContent::Element(PageElement::Image {
                bbox: BoundingBox::default(),
                media_index: 0,
            }),
        };
        assert!(boundary.standard_batch_boundary().is_some());
        let container = PageObject {
            render_layer: ObjectRenderLayer::Base,
            source_offset: Some(0x20),
            content: PageObjectContent::Container(vec![
                object(0x22, ObjectRenderLayer::Masking),
                PageObject {
                    render_layer: ObjectRenderLayer::Top,
                    source_offset: Some(0x30),
                    content: PageObjectContent::Descendant(Box::new(PageObjectContent::Container(
                        vec![object(0x33, ObjectRenderLayer::Top)],
                    ))),
                },
                object(0x38, ObjectRenderLayer::Unresolved),
            ]),
        };
        let page = Page {
            uuid: "traversal".into(),
            width: 192,
            height: 192,
            objects: vec![
                object(0x44, ObjectRenderLayer::Top),
                object(0x66, ObjectRenderLayer::Unresolved),
                object(0x55, ObjectRenderLayer::Masking),
                object(0x11, ObjectRenderLayer::Base),
                boundary,
                container,
            ],
            background_color: None,
            content_bbox: BoundingBox::default(),
            template: None,
            background: Default::default(),
        };
        let object_order: Vec<_> = page
            .composed_objects_with_context()
            .into_iter()
            .map(|(object, allowed)| (object.source_offset.unwrap(), allowed))
            .collect();
        assert_eq!(
            object_order,
            [
                (0x11, true),
                (0x18, true),
                (0x20, true),
                (0x22, true),
                (0x30, false),
                (0x33, false),
                (0x38, true),
                (0x44, true),
                (0x55, true)
            ]
        );
        assert_eq!(
            page.composed_strokes()
                .map(|(object, _)| object.source_offset.unwrap())
                .collect::<Vec<_>>(),
            [0x44, 0x55, 0x11, 0x22, 0x33, 0x38]
        );

        let planned: Vec<_> = page
            .composed_strokes_in_paint_order_with_context()
            .iter()
            .map(|(_, stroke, allowed)| (stroke.color.unwrap().r, *allowed))
            .collect();
        assert_eq!(
            planned,
            [
                (0x11, true),
                (0x22, true),
                (0x33, false),
                (0x38, true),
                (0x44, true),
                (0x55, true)
            ]
        );
        let document = Document {
            pages: vec![page],
            metadata: Default::default(),
        };
        let svg = render_document_svg(&document, &RenderOptions::default())
            .remove(0)
            .svg;
        let positions: Vec<_> = planned
            .iter()
            .map(|(red, _)| {
                svg.find(&format!("#{red:02x}0000"))
                    .expect("stroke color in rendered SVG")
            })
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{svg}");
        assert!(!svg.contains("#660000"));

        let layout = layout_document(&document);
        let replay =
            render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
                .unwrap()
                .svg;
        let xml = roxmltree::Document::parse(&replay).unwrap();
        let replay_order: Vec<_> = xml
            .descendants()
            .filter_map(|node| {
                let index = node
                    .attribute("data-replay-stroke")?
                    .parse::<usize>()
                    .unwrap();
                let color = node
                    .descendants()
                    .find_map(|child| child.attribute("stroke"))
                    .unwrap();
                Some((index, color))
            })
            .collect();
        assert_eq!(
            replay_order,
            [
                (2, "#110000"),
                (3, "#220000"),
                (4, "#330000"),
                (5, "#380000"),
                (0, "#440000"),
                (1, "#550000")
            ]
        );
    }
}
