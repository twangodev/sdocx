use crate::source_summary::{
    AssetDigests, DocumentMetadataSummary, MediaManifestSummary, PageManifestSummary,
};
use sdocx::{LayoutDocument, ObjectType, ParsedDocument, StoredObject};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use wasm_bindgen::JsError;

#[derive(Clone)]
struct ZipPrefix {
    source: Arc<[u8]>,
    length: usize,
}

impl AsRef<[u8]> for ZipPrefix {
    fn as_ref(&self) -> &[u8] {
        &self.source[..self.length]
    }
}

type SourceArchive = zip::ZipArchive<Cursor<ZipPrefix>>;

pub struct Source {
    zip: ZipPrefix,
    archive: Option<SourceArchive>,
    checked_entries: usize,
    stroke_resources: Option<sdocx::StrokeResources>,
    cache: Option<(usize, Vec<u8>)>,
}

fn value<T: Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or_else(|e| json!({"error": e.to_string()}))
}
fn decoded<T: Serialize>(v: sdocx::Result<T>) -> Value {
    match v {
        Ok(v) => value(v),
        Err(e) => json!({"error":e.to_string()}),
    }
}
fn number(v: &Value, key: &str) -> Result<usize, String> {
    v[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("invalid {key}"))
}
fn safe_numbers(v: &mut Value) {
    match v {
        Value::Number(n)
            if n.as_i64()
                .is_some_and(|n| n.unsigned_abs() > 9_007_199_254_740_991)
                || n.as_u64().is_some_and(|n| n > 9_007_199_254_740_991) =>
        {
            *v = Value::String(n.to_string())
        }
        Value::Array(a) => a.iter_mut().for_each(safe_numbers),
        Value::Object(m) => {
            for (k, v) in m {
                if (k.ends_with("_raw") && k.contains("time")) && v.is_number() {
                    *v = Value::String(v.to_string());
                } else {
                    safe_numbers(v);
                }
            }
        }
        _ => {}
    }
}
fn stored_objects_in_file_order(roots: &[StoredObject]) -> impl Iterator<Item = &StoredObject> {
    let mut remaining = roots;
    let mut pending_siblings = Vec::new();
    std::iter::from_fn(move || {
        if remaining.is_empty() {
            remaining = pending_siblings.pop()?;
        }
        let (object, siblings) = remaining.split_first()?;
        remaining = if object.children.is_empty() {
            siblings
        } else {
            if !siblings.is_empty() {
                pending_siblings.push(siblings);
            }
            &object.children
        };
        Some(object)
    })
}

fn nodes(objects: &[StoredObject]) -> Value {
    Value::Array(
        objects
            .iter()
            .map(|o| {
                json!({"offset":o.payload_offset,"size":o.payload_size,
        "type":o.object_type,"children":o.children.len()})
            })
            .collect::<Vec<_>>(),
    )
}

fn stored_page_index(stored_pages: &[sdocx::StoredArchivePage], layout: &LayoutDocument) -> Value {
    let mut first_visible_indices = vec![None; stored_pages.len()];
    for (visible_index, page) in layout.pages.iter().enumerate() {
        if let Some(first_visible) = first_visible_indices.get_mut(page.source_page_index) {
            first_visible.get_or_insert(visible_index);
        }
    }
    stored_pages
        .iter()
        .enumerate()
        .map(|(index, stored)| {
            json!({
                "index": index,
                "visibleIndex": first_visible_indices[index],
                "name": stored.archive_entry,
                "id": stored.page.header.uuid,
            })
        })
        .collect()
}

impl Source {
    pub fn new(bytes: &[u8]) -> Result<Self, JsError> {
        let zip_length =
            sdocx::archive_zip_length(bytes).map_err(|e| JsError::new(&e.to_string()))? as usize;
        Ok(Self {
            zip: ZipPrefix {
                source: Arc::from(bytes),
                length: zip_length,
            },
            archive: None,
            checked_entries: 0,
            stroke_resources: None,
            cache: None,
        })
    }
    fn archive(&mut self) -> Result<&mut SourceArchive, String> {
        match self.archive {
            Some(ref mut archive) => Ok(archive),
            None => {
                let archive =
                    SourceArchive::new(Cursor::new(self.zip.clone())).map_err(|e| e.to_string())?;
                Ok(self.archive.insert(archive))
            }
        }
    }
    fn entry_index(&mut self, name: &str) -> Result<usize, String> {
        let checked = self.checked_entries;
        let archive = self.archive()?;
        let mut index = archive.index_for_name(name);
        // A legacy filename can decode to Unicode without matching its raw ZIP key.
        if index.is_none() && !name.is_ascii() {
            for (i, decoded) in archive.file_names().enumerate() {
                if decoded.map_err(|e| e.to_string())? == name {
                    index = Some(i);
                    break;
                }
            }
        }
        let end = index.map_or(archive.len(), |i| i + 1);
        // Preserve the first entry-open error in file order, including for missing names.
        for i in checked..end {
            archive.by_index(i).map_err(|e| e.to_string())?;
        }
        self.checked_entries = checked.max(end);
        index.ok_or_else(|| "entry not found".into())
    }
    fn entry(&mut self, index: usize) -> Result<&[u8], String> {
        if self.cache.as_ref().map(|c| c.0) != Some(index) {
            // Release the previous expansion before allocating another entry.
            self.cache = None;
            let archive = self.archive()?;
            let entry = archive.by_index(index).map_err(|e| e.to_string())?;
            let limit = super::MAX_BROWSER_ENTRY_SIZE;
            if entry.size() > limit {
                return Err("entry exceeds browser limit".into());
            }
            let mut data = Vec::new();
            entry
                .take(limit + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() as u64 > limit {
                return Err("entry exceeds browser limit".into());
            }
            self.cache = Some((index, data));
        }
        Ok(&self.cache.as_ref().unwrap().1)
    }
    #[cfg(test)]
    pub fn request(
        &mut self,
        parsed: &ParsedDocument,
        layout: &LayoutDocument,
        request: &str,
    ) -> Result<String, String> {
        self.request_with_fonts(parsed, layout, request, &sdocx::fonts::FontBook::default())
    }

    #[cfg(test)]
    pub fn request_with_fonts(
        &mut self,
        parsed: &ParsedDocument,
        layout: &LayoutDocument,
        request: &str,
        fonts: &sdocx::fonts::FontBook,
    ) -> Result<String, String> {
        self.request_with_text_cache(
            parsed,
            layout,
            request,
            fonts,
            &mut sdocx::DocumentTextCache::default(),
        )
    }

    pub fn request_with_text_cache(
        &mut self,
        parsed: &ParsedDocument,
        layout: &LayoutDocument,
        request: &str,
        fonts: &sdocx::fonts::FontBook,
        text_cache: &mut sdocx::DocumentTextCache,
    ) -> Result<String, String> {
        let r: Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let limits = super::browser_parse_options().limits;
        if r["kind"].as_str() == Some("object") && self.stroke_resources.is_none() {
            let resources = if let Some(note) = &parsed.note {
                self.entry_index("note.note")
                    .ok()
                    .and_then(|index| self.entry(index).ok())
                    .and_then(|bytes| note.metadata_with_limits(bytes, &limits).ok())
                    .and_then(|metadata| metadata.string_table)
                    .map(|table| sdocx::StrokeResources::new(&table))
                    .unwrap_or_default()
            } else {
                sdocx::StrokeResources::default()
            };
            self.stroke_resources = Some(resources);
        }
        let mut result = match r["kind"].as_str().unwrap_or("") {
            "index" => {
                let archive = self.archive()?;
                let mut entries = Vec::new();
                for i in 0..archive.len() {
                    let e = archive.by_index(i).map_err(|e| e.to_string())?;
                    let name = e.name().map_err(|e| e.to_string())?;
                    entries.push(json!({"index":i,"name":name,"size":e.size(),"compressedSize":e.compressed_size(),"crc32":e.crc32()}));
                }
                self.checked_entries = archive.len();
                Value::from_iter([
                    ("entries", Value::Array(entries)),
                    ("sourceSize", self.zip.source.len().into()),
                    ("zipLength", self.zip.length.into()),
                    ("pages", stored_page_index(&parsed.stored_pages, layout)),
                ])
            }
            "document" => {
                let metadata =
                    DocumentMetadataSummary::new(&parsed.document.metadata, AssetDigests::Omit);
                json!({"metadata":metadata,"note":parsed.note,"endTag":parsed.end_tag,"endTagSource":parsed.end_tag_source,
                "manifest":parsed.page_manifest.as_ref().map(PageManifestSummary::from),"integrity":parsed.integrity,"diagnostics":parsed.report})
            }
            "bytes" => {
                let offset = number(&r, "offset")?;
                let length = number(&r, "length")?.min(4096);
                let bytes = if r["entry"].is_null() {
                    &self.zip.source[..]
                } else {
                    self.entry(number(&r, "entry")?)?
                };
                if offset > bytes.len() {
                    return Err("byte offset out of bounds".into());
                }
                let end = offset.saturating_add(length).min(bytes.len());
                json!({"offset":offset,"total":bytes.len(),"bytes":&bytes[offset..end]})
            }
            "entry" => {
                let index = number(&r, "entry")?;
                let name = self
                    .archive()?
                    .by_index(index)
                    .map_err(|e| e.to_string())?
                    .name()
                    .map_err(|e| e.to_string())?
                    .into_owned();
                let bytes = self.entry(index)?;
                match name.as_str() {
                    "note.note" => decoded(
                        sdocx::parse_note_bytes_with_limits(bytes, &limits)
                            .and_then(|n| n.metadata_with_limits(bytes, &limits)),
                    ),
                    "media/mediaInfo.dat" => decoded(
                        sdocx::parse_media_manifest_bytes_with_limits(bytes, &limits)
                            .map(|manifest| value(MediaManifestSummary::from(&manifest))),
                    ),
                    "pageIdInfo.dat" => decoded(
                        sdocx::parse_page_manifest_bytes_with_limits(bytes, &limits)
                            .map(|manifest| value(PageManifestSummary::from(&manifest))),
                    ),
                    "end_tag.bin" => {
                        decoded(sdocx::parse_end_tag_bytes_with_limits(bytes, &limits))
                    }
                    _ => {
                        json!({"name":name,"byteLength":bytes.len(),"description":"Select a stored page for decoded objects; other payloads are available as raw bytes."})
                    }
                }
            }
            "page" | "layer" | "object" | "replay" | "background" | "replay-svg" => {
                let page_index = number(&r, "page")?;
                let stored = parsed
                    .stored_pages
                    .get(page_index)
                    .ok_or("page out of bounds")?;
                let entry = self.entry_index(&stored.archive_entry)?;
                let bytes = self.entry(entry)?;
                match r["kind"].as_str().unwrap() {
                    "page" => {
                        json!({"entry":entry,"header":stored.page.header,"integrityOffset":stored.page.integrity_offset,"semanticObjects":parsed.document.pages[page_index].objects,"template":parsed.document.pages[page_index].template,"backgroundColor":parsed.document.pages[page_index].background_color,"background":parsed.document.pages[page_index].background,"contentBounds":parsed.document.pages[page_index].content_bbox,"currentLayer":stored.page.layers.current_layer_index,
                        "layers":stored.page.layers.layers.iter().enumerate().map(|(i,l)| json!({"index":i,"number":l.number,"objects":l.objects.len(),"offset":l.header_offset})).collect::<Vec<_>>() })
                    }
                    "layer" => {
                        let layer = stored
                            .page
                            .layers
                            .layers
                            .get(number(&r, "layer")?)
                            .ok_or("layer out of bounds")?;
                        Value::from_iter([
                            ("entry", entry.into()),
                            ("offset", layer.header_offset.into()),
                            ("headerSize", layer.header_size.into()),
                            ("metadataOffset", layer.metadata_offset.into()),
                            ("flags", json!([layer.flags_1, layer.flags_2])),
                            ("number", layer.number.into()),
                            ("headerExtra", json!(layer.header_extra)),
                            ("integrity", json!(layer.integrity_trailer)),
                            (
                                "metadata",
                                decoded(layer.metadata_with_limits(bytes, &limits)),
                            ),
                            ("objects", nodes(&layer.objects)),
                        ])
                    }
                    "object" => {
                        let offset = number(&r, "offset")?;
                        let o = stored
                            .page
                            .layers
                            .layers
                            .iter()
                            .flat_map(|layer| stored_objects_in_file_order(&layer.objects))
                            .find(|object| object.payload_offset == offset)
                            .ok_or("object not found")?;
                        let base = o.base_metadata(bytes);
                        let flexible = match &base {
                            Ok(b) => decoded(b.flexible_metadata_with_limits(&limits)),
                            Err(e) => json!({"error":e.to_string()}),
                        };
                        let metadata = match o.object_type {
                            ObjectType::Stroke => {
                                decoded(o.stroke_metadata_with_limits(bytes, &limits))
                            }
                            ObjectType::Formula => {
                                decoded(o.formula_metadata_with_limits(bytes, &limits))
                            }
                            ObjectType::Plot => {
                                decoded(o.plot_metadata_with_limits(bytes, &limits))
                            }
                            ObjectType::Math => {
                                decoded(o.math_metadata_with_limits(bytes, &limits))
                            }
                            _ => Value::Null,
                        };
                        let base = decoded(base);
                        let stroke = if o.object_type == ObjectType::Stroke {
                            let stroke = o.decode_stroke(bytes, &limits);
                            decoded(stroke.map(|mut stroke| {
                                self.stroke_resources
                                    .as_ref()
                                    .expect("object requests initialize stroke resources")
                                    .resolve(&mut stroke);
                                stroke
                            }))
                        } else {
                            Value::Null
                        };
                        Value::from_iter([
                            ("entry", entry.into()),
                            ("offset", offset.into()),
                            ("size", o.payload_size.into()),
                            ("declaredSize", o.declared_size.into()),
                            ("type", json!(o.object_type)),
                            ("integrity", json!(o.integrity_trailer)),
                            ("base", base),
                            ("flexible", flexible),
                            ("metadata", metadata),
                            ("stroke", stroke),
                            ("objects", nodes(&o.children)),
                        ])
                    }
                    "background" | "replay-svg" => {
                        let replay = r["kind"] == "replay-svg";
                        let visible_index = layout
                            .pages
                            .iter()
                            .position(|p| p.source_page_index == page_index);
                        let owned_preview;
                        let (preview_layout, preview_index) =
                            if replay && let Some(index) = visible_index {
                                (layout, index)
                            } else {
                                let mut preview = visible_index
                                    .map(|index| layout.pages[index].clone())
                                    .unwrap_or_else(|| sdocx::LayoutPage {
                                        source_page_index: page_index,
                                        body_text: None,
                                        page: parsed.document.pages[page_index].clone(),
                                    });
                                if !replay {
                                    preview.page.clear_strokes();
                                }
                                owned_preview = LayoutDocument {
                                    pages: vec![preview],
                                    stored_page_count: layout.stored_page_count,
                                    omitted_trailing_blank_page: false,
                                };
                                (&owned_preview, 0)
                            };
                        let mut options = sdocx::RenderOptions::default();
                        options.color_mode = match r["colorMode"].as_str() {
                            Some("dark") => sdocx::RenderColorMode::Dark,
                            Some("light") => sdocx::RenderColorMode::Light,
                            _ => sdocx::RenderColorMode::Auto,
                        };
                        options.invert_pdf_paper = r["invertPdfPaper"].as_bool().unwrap_or(false);
                        let background = if replay {
                            text_cache.render_layout_page_replay_svg(
                                &parsed.document,
                                preview_layout,
                                preview_index,
                                &options,
                                fonts,
                            )
                        } else {
                            text_cache.render_layout_page_svg(
                                &parsed.document,
                                preview_layout,
                                preview_index,
                                &options,
                                fonts,
                            )
                        }
                        .ok_or("cannot render page")?;
                        let page = &preview_layout.pages[preview_index].page;
                        let theme = sdocx::RenderTheme::for_rendered_page(
                            page,
                            &parsed.document.metadata,
                            &options,
                            &background.background_diagnostics,
                        );
                        Value::from_iter([
                            ("svg", Value::String(background.svg)),
                            ("defaultInk", theme.default_ink().into()),
                        ])
                    }
                    _ => {
                        let strokes = parsed.document.pages[page_index]
                            .replay_strokes(false)
                            .map(|item| json!({
                                "offset": item.object.source_offset,
                                "geometry": item.geometry,
                                "stroke": item.stroke,
                                "milliseconds": item.stroke.rendering.as_ref().is_some_and(|rendering|
                                    rendering.properties.millisecond_timestamps)
                            }))
                            .collect::<Vec<_>>();
                        let layer = &stored.page.layers.layers
                            [usize::from(stored.page.layers.current_layer_index)];
                        let source_objects: HashMap<_, _> =
                            stored_objects_in_file_order(&layer.objects)
                                .map(|object| (object.payload_offset, object))
                                .collect();
                        let objects = parsed.document.pages[page_index]
                            .composed_objects()
                            .filter_map(|object| {
                                let offset = object.source_offset?;
                                let stored = source_objects.get(&offset)?;
                                let bbox = stored.base_metadata(bytes).ok().map(|base| base.bbox);
                                Some(json!({"offset":offset,"bbox":bbox,"type":stored.object_type}))
                            })
                            .collect::<Vec<_>>();
                        Value::from_iter([
                            ("entry", entry.into()),
                            ("width", stored.page.header.width.into()),
                            ("height", stored.page.header.height.into()),
                            ("strokes", Value::Array(strokes)),
                            ("objects", Value::Array(objects)),
                        ])
                    }
                }
            }
            _ => return Err("unknown debugger request".into()),
        };
        safe_numbers(&mut result);
        serde_json::to_string(&result).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integers_remain_exact() {
        let mut v = json!({"large":u64::MAX,"modified_time_raw":42,"small":42});
        safe_numbers(&mut v);
        assert_eq!(v["large"], u64::MAX.to_string());
        assert_eq!(v["modified_time_raw"], "42");
        assert_eq!(v["small"], 42);
    }
}

#[cfg(test)]
#[path = "debugger_test_support.rs"]
pub(crate) mod support;

#[cfg(test)]
mod source_tests {
    use super::*;
    use std::io::Write;
    fn fixture() -> Vec<u8> {
        let page = support::page(&[vec![support::object(99, &[1, 2, 3], &[])]], 0, &[]);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("page.page", page), ("unknown.bin", vec![65; 8193])] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }
    #[test]
    fn legacy_page_name_roundtrips_from_the_index_to_the_debugger() {
        let mut bytes = fixture();
        // CP437 é in the local header and the central directory.
        for _ in 0..2 {
            let start = bytes.windows(9).position(|w| w == b"page.page").unwrap();
            bytes[start] = 0x82;
        }
        let parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(&bytes).unwrap();
        let mut ask = |request: &str| -> Value {
            serde_json::from_str(&source.request(&parsed, &layout, request).unwrap()).unwrap()
        };
        let index = ask(r#"{"kind":"index"}"#);
        assert_eq!(index["entries"][0]["name"], "éage.page");
        assert_eq!(index["pages"][0]["name"], "éage.page");
        assert_eq!(ask(r#"{"kind":"entry","entry":0}"#)["name"], "éage.page");
        assert_eq!(ask(r#"{"kind":"page","page":0}"#)["entry"], 0);
    }

    #[test]
    fn replay_and_exports_share_resolved_pen_inputs_and_prepared_geometry() {
        let bytes = include_bytes!("../../sdocx-cli/tests/fixtures/marker2-scale.sdocx");
        let parsed = sdocx::parse_bytes_detailed(bytes).unwrap();
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(bytes).unwrap();
        let replay: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        let items = replay["strokes"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["geometry"]["profile"], "Marker2");
        assert_eq!(items[0]["geometry"]["support"], "reconstructed");
        assert_eq!(items[1]["geometry"]["profile"], "FountainPen");
        assert_eq!(items[1]["geometry"]["support"], "approximate");
        for (item, (_, stroke)) in items
            .iter()
            .zip(parsed.document.pages[0].composed_strokes())
        {
            // Include the debugger's raw-time normalization and wire roundtrip.
            let mut expected = json!({
                "stroke": stroke,
                "geometry": sdocx::prepare_stroke_for_page(stroke, false)
            });
            safe_numbers(&mut expected);
            let expected: Value = serde_json::from_str(&expected.to_string()).unwrap();
            assert_eq!(item["stroke"], expected["stroke"]);
            assert_eq!(item["geometry"], expected["geometry"]);
        }
        let request = json!({"kind":"object","page":0,"offset":items[0]["offset"]}).to_string();
        let first: Value =
            serde_json::from_str(&source.request(&parsed, &layout, &request).unwrap()).unwrap();
        assert_eq!(
            first["stroke"]["rendering"]["pen_name"].as_str().unwrap(),
            items[0]["stroke"]["rendering"]["pen_name"]
                .as_str()
                .unwrap(),
        );
        let note_entry = source.entry_index("note.note").unwrap();
        source
            .request(
                &parsed,
                &layout,
                &json!({"kind":"bytes","entry":note_entry,"offset":0,"length":1}).to_string(),
            )
            .unwrap();
        let after_cache_replacement: Value =
            serde_json::from_str(&source.request(&parsed, &layout, &request).unwrap()).unwrap();
        assert_eq!(after_cache_replacement, first);
    }

    #[test]
    fn raw_bytes_include_the_end_tag_before_the_directory_is_opened() {
        let mut bytes = fixture();
        let zip_length = bytes.len();
        let parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
        let layout = sdocx::layout_document(&parsed.document);
        bytes.extend_from_slice(b"\x16\x00Document for S-Pen SDK");
        let mut source = Source::new(&bytes).unwrap();
        let request = json!({"kind":"bytes", "offset":zip_length-1, "length":4096});
        let result: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, &request.to_string())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(result["bytes"], json!(&bytes[zip_length - 1..]));
        let index: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"index"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(index["zipLength"], zip_length);
        assert_eq!(index["sourceSize"], bytes.len());

        let directory = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[directory] = 0;
        let mut source = Source::new(&bytes).unwrap();
        assert!(
            source
                .request(&parsed, &layout, &request.to_string())
                .is_ok()
        );
        assert!(
            source
                .request(&parsed, &layout, r#"{"kind":"index"}"#)
                .is_err()
        );
    }

    #[test]
    fn name_lookup_validates_earlier_entries_even_after_reading_the_requested_entry() {
        let valid = fixture();
        let directory = valid.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        let corrupt_local_signature = (0, 0);
        let unsupported_compression_method = (directory + 10, 98);
        for (offset, replacement) in [corrupt_local_signature, unsupported_compression_method] {
            let mut bytes = valid.clone();
            bytes[offset] = replacement;
            let mut source = Source::new(&bytes).unwrap();
            assert_eq!(source.entry(1).unwrap().len(), 8193);
            let error = source.entry(0).unwrap_err();
            assert_eq!(source.entry_index("unknown.bin").unwrap_err(), error);
            assert_eq!(source.entry(1).unwrap().len(), 8193);
        }
    }

    #[test]
    fn lazy_bytes_are_bounded_and_entry_cache_is_replaced() {
        let bytes = fixture();
        let parsed = sdocx::parse_bytes_detailed_with_options(
            &bytes,
            &super::super::browser_parse_options(),
        )
        .unwrap();
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(&bytes).unwrap();
        let mut ask = |r: Value| -> Result<Value, String> {
            serde_json::from_str(&source.request(&parsed, &layout, &r.to_string())?)
                .map_err(|e| e.to_string())
        };
        let result = ask(json!({"kind":"bytes","entry":1,"offset":0,"length":10000})).unwrap();
        assert_eq!(result["bytes"].as_array().unwrap().len(), 4096);
        assert!(ask(json!({"kind":"bytes","entry":1,"offset":9000,"length":1})).is_err());
        assert!(ask(json!({"kind":"bytes","entry":99,"offset":0,"length":1})).is_err());
        let end = ask(json!({"kind":"bytes","entry":1,"offset":8192,"length":4096})).unwrap();
        assert_eq!(end["bytes"], json!([65]));
        let raw = ask(json!({"kind":"bytes","entry":null,"offset":0,"length":4})).unwrap();
        assert_eq!(raw["bytes"], json!([80, 75, 3, 4]));
        ask(json!({"kind":"bytes","entry":0,"offset":0,"length":1})).unwrap();
        assert_eq!(source.cache.as_ref().unwrap().0, 0);
    }
    #[test]
    fn replay_borrows_semantic_strokes_instead_of_decoding_the_source_again() {
        let bytes = fixture();
        let mut parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
        let offset = parsed.stored_pages[0].page.layers.layers[0].objects[0].payload_offset;
        let mut object = sdocx::PageObject::from(sdocx::Stroke {
            rendering: None,
            bbox: sdocx::BoundingBox::default(),
            points: vec![
                sdocx::Point { x: 10., y: 10. },
                sdocx::Point { x: 20., y: 20. },
            ],
            pressures: Vec::new(),
            timestamps: vec![10, 20],
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: Some(sdocx::Color { r: 255, g: 0, b: 0 }),
            pen_width: 2.,
        });
        object.source_offset = Some(offset);
        parsed.document.pages[0].objects.push(object);
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(&bytes).unwrap();
        let replay: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        let strokes = replay["strokes"].as_array().unwrap();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["offset"], offset);
        assert_eq!(strokes[0]["stroke"]["color"], json!({"r":255,"g":0,"b":0}));
        assert_eq!(strokes[0]["stroke"]["timestamps"], json!([10, 20]));
        let svg: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay-svg","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        assert!(
            svg["svg"]
                .as_str()
                .unwrap()
                .contains("data-replay-stroke=\"0\"")
        );
        assert!(svg["svg"].as_str().unwrap().contains("#ff0000"));
    }

    #[test]
    fn replay_hit_targets_follow_semantic_selection_and_paint_order() {
        fn base(visible: bool) -> Vec<u8> {
            let fixed = [
                5500_u32.to_le_bytes().to_vec(),
                3_u16.to_le_bytes().to_vec(),
                b"hit".to_vec(),
                0_i64.to_le_bytes().to_vec(),
                [8.0_f64, 8.0, 32.0, 32.0]
                    .into_iter()
                    .flat_map(f64::to_le_bytes)
                    .collect(),
                0_i32.to_le_bytes().to_vec(),
                vec![0],
            ]
            .concat();
            let size = (18 + fixed.len()) as u32;
            [
                size.to_le_bytes().to_vec(),
                0_i16.to_le_bytes().to_vec(),
                size.to_le_bytes().to_vec(),
                vec![2],
                (u16::from(visible) << 3).to_le_bytes().to_vec(),
                vec![4],
                0_u32.to_le_bytes().to_vec(),
                fixed,
            ]
            .concat()
        }
        let bytes = support::archive(&support::page(
            &[vec![
                support::object(99, &base(false), &[support::object(99, &base(true), &[])]),
                support::object(99, &base(true), &[]),
                support::object(99, &base(true), &[]),
            ]],
            0,
            &[],
        ));
        let mut parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
        let stored = &parsed.stored_pages[0].page.layers.layers[0].objects;
        let offsets = [
            stored[0].payload_offset,
            stored[0].children[0].payload_offset,
            stored[1].payload_offset,
            stored[2].payload_offset,
        ];
        let stroke = sdocx::Stroke {
            rendering: None,
            bbox: sdocx::BoundingBox {
                x_min: 8.,
                y_min: 8.,
                x_max: 32.,
                y_max: 32.,
            },
            points: vec![
                sdocx::Point { x: 10., y: 10. },
                sdocx::Point { x: 20., y: 20. },
            ],
            pressures: Vec::new(),
            timestamps: vec![10, 20],
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 2.,
        };
        let mut top = sdocx::PageObject::from(stroke.clone());
        top.render_layer = sdocx::ObjectRenderLayer::Top;
        top.source_offset = Some(offsets[2]);
        let mut singleton = stroke.clone();
        singleton.points.truncate(1);
        singleton.timestamps.truncate(1);
        let child = sdocx::PageObject {
            render_layer: sdocx::ObjectRenderLayer::Base,
            source_offset: Some(offsets[1]),
            content: sdocx::PageObjectContent::Descendant(Box::new(
                sdocx::PageObjectContent::Stroke(singleton),
            )),
        };
        let mut container = sdocx::PageObject::from(stroke.clone());
        container.source_offset = Some(offsets[0]);
        container.content = sdocx::PageObjectContent::Container(vec![child]);
        let mut rejected = sdocx::PageObject::from(stroke);
        rejected.render_layer = sdocx::ObjectRenderLayer::Other(-1);
        rejected.source_offset = Some(offsets[3]);
        parsed.document.pages[0].objects = vec![top, container, rejected];
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(&bytes).unwrap();
        let replay: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        let targets = replay["objects"].as_array().unwrap();
        assert_eq!(
            targets
                .iter()
                .map(|target| target["offset"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [offsets[0] as u64, offsets[1] as u64, offsets[2] as u64]
        );
        assert!(
            targets
                .iter()
                .all(|target| target["bbox"]
                    == json!({"x_min":8.,"y_min":8.,"x_max":32.,"y_max":32.}))
        );
        assert!(
            targets
                .iter()
                .all(|target| target["type"] == json!({"Other":99}))
        );
        let strokes = replay["strokes"].as_array().unwrap();
        assert_eq!(
            strokes
                .iter()
                .map(|stroke| stroke["offset"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [offsets[2] as u64, offsets[1] as u64]
        );
        assert_eq!(strokes[1]["stroke"]["points"], json!([{"x":10.,"y":10.}]));
        assert_eq!(strokes[1]["geometry"]["points"], json!([]));
        assert_eq!(strokes[1]["geometry"]["sample_ends"], json!([0]));
        let preview: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay-svg","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        let svg = preview["svg"].as_str().unwrap();
        let ids: Vec<_> = svg
            .split("data-replay-stroke=\"")
            .skip(1)
            .map(|group| group.split_once('"').unwrap().0)
            .collect();
        // The base-pass singleton paints nothing but still owns timeline index 1.
        assert_eq!(ids, ["1", "0"]);
        assert!(source.stroke_resources.is_none());
    }

    #[test]
    fn replay_reuses_layout_identity_and_renders_background_only_on_request() {
        let bytes = fixture();
        let mut parsed = sdocx::parse_bytes_detailed_with_options(
            &bytes,
            &super::super::browser_parse_options(),
        )
        .unwrap();
        parsed.document.metadata.default_page_dimensions = Some((1080, 1527));
        parsed.document.metadata.orientation = Some(0);
        parsed.document.pages[0].template = Some(sdocx::PageTemplate {
            id: 7,
            source: sdocx::PageTemplateSource::BuiltIn,
        });
        parsed.document.pages[0].background.width = Some(1080);
        let layout = sdocx::layout_document(&parsed.document);
        let mut source = Source::new(&bytes).unwrap();
        let index: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"index"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(index["pages"][0]["visibleIndex"], 0);
        let replay: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"replay","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        assert!(replay.get("background").is_none());
        let background: Value = serde_json::from_str(
            &source
                .request(
                    &parsed,
                    &layout,
                    r#"{"kind":"background","page":0,"colorMode":"dark"}"#,
                )
                .unwrap(),
        )
        .unwrap();
        let mut options = sdocx::RenderOptions::default();
        options.color_mode = sdocx::RenderColorMode::Dark;
        let expected =
            sdocx::render_layout_page_svg(&parsed.document, &layout, 0, &options).unwrap();
        assert!(expected.svg.contains("data-page-template=\"dots\""));
        let metadata: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"document"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            metadata["metadata"]["default_page_dimensions"],
            json!([1080, 1527])
        );
        let page: Value = serde_json::from_str(
            &source
                .request(&parsed, &layout, r#"{"kind":"page","page":0}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(page["background"]["width"], 1080);
        assert_eq!(background["svg"], expected.svg);
        assert_eq!(background["defaultInk"], "#ffffff");
    }

    #[test]
    fn index_and_previews_follow_the_current_layout_for_each_request() {
        let page = support::page(&[vec![support::object(99, &[1, 2, 3], &[])]], 0, &[]);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["first.page", "second.page"] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&page).unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        let mut parsed = sdocx::parse_bytes_detailed_with_options(
            &bytes,
            &super::super::browser_parse_options(),
        )
        .unwrap();
        assert_eq!(parsed.document.pages.len(), 2);
        for (index, page) in parsed.document.pages.iter_mut().enumerate() {
            page.width = 64;
            page.height = 64;
            page.background_color = Some(sdocx::Color {
                r: 20 + index as u8 * 40,
                g: 30,
                b: 40,
            });
        }
        parsed.document.pages[1].objects.push(
            sdocx::Stroke {
                rendering: None,
                bbox: sdocx::BoundingBox {
                    x_min: 10.,
                    y_min: 10.,
                    x_max: 30.,
                    y_max: 30.,
                },
                points: vec![
                    sdocx::Point { x: 10., y: 10. },
                    sdocx::Point { x: 30., y: 30. },
                ],
                pressures: Vec::new(),
                timestamps: vec![10, 20],
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: Some(sdocx::Color { r: 255, g: 0, b: 0 }),
                pen_width: 2.,
            }
            .into(),
        );
        let first = sdocx::LayoutPage {
            source_page_index: 0,
            page: parsed.document.pages[0].clone(),
            body_text: None,
        };
        let selected = sdocx::LayoutPage {
            source_page_index: 1,
            page: parsed.document.pages[1].clone(),
            body_text: None,
        };
        let mut later_duplicate = selected.clone();
        later_duplicate.page.background_color = Some(sdocx::Color { r: 0, g: 255, b: 0 });
        let layout = LayoutDocument {
            pages: vec![
                sdocx::LayoutPage {
                    source_page_index: usize::MAX,
                    ..first.clone()
                },
                selected,
                first.clone(),
                later_duplicate,
            ],
            stored_page_count: 2,
            omitted_trailing_blank_page: false,
        };
        let omitted = LayoutDocument {
            pages: vec![first],
            stored_page_count: 2,
            omitted_trailing_blank_page: true,
        };
        let fonts = sdocx::fonts::FontBook::default();
        let mut text_cache = sdocx::DocumentTextCache::default();
        let mut source = Source::new(&bytes).unwrap();
        for (layout, expected_indices) in [
            (&layout, json!([2, 1])),
            (&omitted, json!([0, null])),
            (&layout, json!([2, 1])),
        ] {
            let index: Value = serde_json::from_str(
                &source
                    .request(&parsed, layout, r#"{"kind":"index"}"#)
                    .unwrap(),
            )
            .unwrap();
            let visible_indices: Value = index["pages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|page| page["visibleIndex"].clone())
                .collect();
            assert_eq!(visible_indices, expected_indices);
            for (request_color_mode, color_mode) in [
                ("dark", sdocx::RenderColorMode::Dark),
                ("light", sdocx::RenderColorMode::Light),
                ("auto", sdocx::RenderColorMode::Auto),
            ] {
                for replay in [true, false] {
                    // Match the original single-page preview contract, including
                    // first source-page match and fallback without body slices.
                    let mut preview = layout
                        .pages
                        .iter()
                        .find(|p| p.source_page_index == 1)
                        .cloned()
                        .unwrap_or_else(|| sdocx::LayoutPage {
                            source_page_index: 1,
                            body_text: None,
                            page: parsed.document.pages[1].clone(),
                        });
                    if !replay {
                        preview.page.clear_strokes();
                    }
                    let preview_layout = LayoutDocument {
                        pages: vec![preview],
                        stored_page_count: 2,
                        omitted_trailing_blank_page: false,
                    };
                    let mut options = sdocx::RenderOptions::default();
                    options.color_mode = color_mode;
                    let theme = sdocx::RenderTheme::resolve(
                        &preview_layout.pages[0].page,
                        &parsed.document.metadata,
                        color_mode,
                    );
                    let expected = if replay {
                        sdocx::render_layout_page_replay_svg_with_fonts(
                            &parsed.document,
                            &preview_layout,
                            0,
                            &options,
                            &fonts,
                        )
                    } else {
                        sdocx::render_layout_page_svg_with_fonts(
                            &parsed.document,
                            &preview_layout,
                            0,
                            &options,
                            &fonts,
                        )
                    }
                    .unwrap();
                    let kind = if replay { "replay-svg" } else { "background" };
                    let request = json!({
                        "kind": kind,
                        "page": 1,
                        "colorMode": request_color_mode,
                    })
                    .to_string();
                    let actual: Value = serde_json::from_str(
                        &source
                            .request_with_text_cache(
                                &parsed,
                                layout,
                                &request,
                                &fonts,
                                &mut text_cache,
                            )
                            .unwrap(),
                    )
                    .unwrap();
                    assert_eq!(actual["svg"], expected.svg, "{request}");
                    assert_eq!(actual["defaultInk"], theme.default_ink(), "{request}");
                    assert_eq!(
                        actual["svg"]
                            .as_str()
                            .unwrap()
                            .contains("data-replay-stroke"),
                        replay
                    );
                }
            }
        }
    }

    #[test]
    fn unknown_objects_remain_inspectable_with_local_metadata_errors() {
        let unknown = support::object(99, &[1, 2, 3], &[]);
        let nested = support::object(98, &[], &[unknown.clone(), unknown.clone()]);
        let bytes = support::archive(&support::page(&[vec![unknown], vec![nested]], 0, &[]));
        let parsed = sdocx::parse_bytes_detailed_with_options(
            &bytes,
            &super::super::browser_parse_options(),
        )
        .unwrap();
        let layout = sdocx::layout_document(&parsed.document);
        let layers = &parsed.stored_pages[0].page.layers.layers;
        let mut source = Source::new(&bytes).unwrap();
        for stored in [&layers[0].objects[0], &layers[1].objects[0].children[1]] {
            let offset = stored.payload_offset;
            let request = json!({"kind":"object","page":0,"offset":offset});
            let object: Value = serde_json::from_str(
                &source
                    .request(&parsed, &layout, &request.to_string())
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(object["offset"], offset);
            assert_eq!(object["size"], 3);
            assert!(object["base"]["error"].is_string());
        }
        assert!(
            source
                .request(&parsed, &layout, r#"{"kind":"object","page":0,"offset":0}"#)
                .is_err()
        );
    }
}
