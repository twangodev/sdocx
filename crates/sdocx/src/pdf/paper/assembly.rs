//! Validate output page assignments and graft the retained PDF page graphs.

mod graph_import;
mod tagged_output;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

pub(super) use self::graph_import::can_preserve_source;
use self::graph_import::{GraphCloner, SourceImport};
#[cfg(test)]
pub(super) use self::tagged_output::struct_parent_tree;
use self::tagged_output::{TaggedOutput, TaggedOverlay};

use super::source_pdf::{
    ParsedPdf, content_items, contents_bytes, deref, inherited_optional, obj_dict, page_geometry,
    source_graphics_state_depth,
};

pub(super) fn form_number(value: f64) -> Result<Object, String> {
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value < -(i64::MIN as f64) {
        Ok(Object::Integer(value as i64))
    } else {
        let real = value as f32;
        if !real.is_finite() {
            return Err("overlay Form coordinate exceeds finite f32 range".into());
        }
        if value != 0.0 && real == 0.0 {
            return Err("overlay Form coordinate underflows f32 range".into());
        }
        if f64::from(real) < i64::MIN as f64 || f64::from(real) >= -(i64::MIN as f64) {
            return Err("overlay Form coordinate exceeds serializable integer range".into());
        }
        Ok(Object::Real(real))
    }
}

/// A source document admitted to the output assembler. `key` is the retained
/// resource identity from the note archive, not a guessed page relationship.
#[cfg(test)]
pub(super) struct SourcePdf<'a> {
    pub(super) key: &'a str,
    pub(super) bytes: &'a [u8],
}

/// One output page. Imported pages carry explicit native-derived placement;
/// continuation pages contain the SDK-rendered note page only.
pub(super) enum OutputPage<'a> {
    Imported {
        source_key: &'a str,
        source_page_index: i32,
        overlay_bytes: &'a [u8],
        overlay_page_number: u32,
        display_to_source: [f64; 6],
        clip: [f64; 4],
    },
    OverlayOnly {
        overlay_bytes: &'a [u8],
        overlay_page_number: u32,
    },
}

/// Assemble the exact output topology selected by the document-aware caller.
/// No fit, scale, page index, or clipping decision is inferred here.
#[cfg(test)]
pub(super) fn assemble_output_pages(
    sources: &[SourcePdf<'_>],
    output_pages: &[OutputPage<'_>],
) -> Result<Vec<u8>, String> {
    let mut parsed = std::collections::BTreeMap::<String, ParsedPdf>::new();
    for source in sources {
        if parsed.contains_key(source.key) {
            return Err(format!("duplicate source PDF key {:?}", source.key));
        }
        parsed.insert(
            source.key.to_owned(),
            parse_source_pdf(source.key, source.bytes)?,
        );
    }
    assemble_prepared_output_pages(&parsed, output_pages)
}

#[cfg(test)]
fn parse_source_pdf(key: &str, bytes: &[u8]) -> Result<ParsedPdf, String> {
    if bytes.len() > 1024 * 1024 * 1024 {
        return Err(format!(
            "source PDF {key:?} exceeds the 1 GiB admission limit"
        ));
    }
    let source = Document::load_mem(bytes)
        .map(ParsedPdf::new)
        .map_err(|error| error.to_string())?;
    if source.pages.is_empty() {
        return Err(format!("source PDF {key:?} has no pages"));
    }
    Ok(source)
}

/// Resolved identities admitted before allocating any output graph objects.
pub(super) struct ValidatedAssemblyInputs<'a> {
    overlays: Vec<ParsedPdf>,
    pages: Vec<ValidatedAssemblyPage<'a>>,
    selected_sources: HashMap<&'a str, &'a ParsedPdf>,
}

struct ValidatedAssemblyPage<'a> {
    overlay_index: usize,
    overlay_page_id: ObjectId,
    imported: Option<ValidatedImportedPage<'a>>,
}

struct ValidatedImportedPage<'a> {
    source_key: &'a str,
    source: &'a ParsedPdf,
    source_page_id: ObjectId,
    display_to_source: [f64; 6],
    clip: [f64; 4],
}

pub(super) fn validate_output_count(count: usize) -> Result<(), String> {
    if count == 0 {
        return Err("PDF paper output must contain at least one page".into());
    }
    if count > 10_000 {
        return Err("PDF paper output exceeds 10,000 pages".into());
    }
    Ok(())
}

pub(super) fn validate_assembly_inputs<'a>(
    parsed: &'a std::collections::BTreeMap<String, ParsedPdf>,
    output_pages: &[OutputPage<'_>],
) -> Result<ValidatedAssemblyInputs<'a>, String> {
    validate_output_count(output_pages.len())?;
    let mut overlays = Vec::new();
    let mut pages = Vec::with_capacity(output_pages.len());
    let mut overlay_by_buffer = HashMap::<(usize, usize), usize>::new();
    let mut selected_sources = HashMap::new();
    for page in output_pages {
        let (bytes, number, imported) = match page {
            OutputPage::Imported {
                source_key,
                source_page_index,
                overlay_bytes,
                overlay_page_number,
                display_to_source,
                clip,
            } => {
                if !display_to_source.iter().all(|v| v.is_finite()) {
                    return Err("overlay placement matrix contains non-finite values".into());
                }
                if !clip.iter().all(|v| v.is_finite())
                    || !(clip[2] - clip[0]).is_finite()
                    || !(clip[3] - clip[1]).is_finite()
                    || clip[2] <= clip[0]
                    || clip[3] <= clip[1]
                {
                    return Err("overlay clip must have positive finite width and height".into());
                }
                let (source_key, source) = parsed
                    .get_key_value(*source_key)
                    .ok_or_else(|| format!("missing source PDF binding {:?}", source_key))?;
                let number = u32::try_from(*source_page_index)
                    .ok()
                    .and_then(|v| v.checked_add(1))
                    .ok_or("source page index must be a nonnegative 32-bit index")?;
                let Some(&source_page_id) = source.pages.get(&number) else {
                    return Err(format!(
                        "source page index {} is out of range for {:?}",
                        source_page_index, source_key
                    ));
                };
                selected_sources.insert(source_key.as_str(), source);
                (
                    overlay_bytes,
                    *overlay_page_number,
                    Some(ValidatedImportedPage {
                        source_key,
                        source,
                        source_page_id,
                        display_to_source: *display_to_source,
                        clip: *clip,
                    }),
                )
            }
            OutputPage::OverlayOnly {
                overlay_bytes,
                overlay_page_number,
            } => (overlay_bytes, *overlay_page_number, None),
        };
        if bytes.len() > 1024 * 1024 * 1024 {
            return Err("overlay PDF exceeds the 1 GiB admission limit".into());
        }
        let buffer_key = (bytes.as_ptr() as usize, bytes.len());
        let (overlay_index, first_use) = if let Some(index) = overlay_by_buffer.get(&buffer_key) {
            (*index, false)
        } else {
            let overlay = Document::load_mem(bytes)
                .map(ParsedPdf::new)
                .map_err(|e| e.to_string())?;
            let index = overlays.len();
            overlays.push(overlay);
            overlay_by_buffer.insert(buffer_key, index);
            (index, true)
        };
        let overlay = &overlays[overlay_index];
        let overlay_page_id = overlay
            .pages
            .get(&number)
            .copied()
            .ok_or_else(|| format!("overlay page number {number} is missing"))?;
        let overlay_page = overlay
            .doc
            .get_dictionary(overlay_page_id)
            .map_err(|e| e.to_string())?;
        if matches!(page, OutputPage::Imported { .. }) && overlay_page.has(b"Annots") {
            return Err(
                "overlay page annotations cannot be represented by the imported-page Form".into(),
            );
        }
        if first_use && !overlay_catalog_is_graftable(&overlay.doc)? {
            return Err(
                "overlay PDF has document-level context that cannot be retained by page grafting"
                    .into(),
            );
        }
        pages.push(ValidatedAssemblyPage {
            overlay_index,
            overlay_page_id,
            imported,
        });
    }
    // A single source catalog can be retained wholesale. Combining unrelated
    // catalogs would silently lose document-level rendering context (OCGs,
    // structure trees, output intents, AcroForm, etc.), so reject that case.
    if selected_sources.len() > 1 {
        for (key, source) in &selected_sources {
            if !catalog_is_page_tree_only(&source.doc)? {
                return Err(format!(
                    "cannot combine source PDF {:?}: document catalog has global context that cannot be merged safely",
                    key
                ));
            }
        }
    }

    Ok(ValidatedAssemblyInputs {
        overlays,
        pages,
        selected_sources,
    })
}

/// All identities needed before cloning catalog or page graphs. Annotation
/// occurrence IDs remain distinct from canonical IDs used by cross-page links.
struct AssemblyIdentities<'a> {
    pages_root_id: ObjectId,
    output_page_ids: Vec<ObjectId>,
    tagged: TaggedOutput,
    source_imports: std::collections::BTreeMap<&'a str, SourceImport<'a>>,
}

fn reserve_assembly_identities<'a>(
    inputs: &ValidatedAssemblyInputs<'a>,
    output: &mut Document,
) -> Result<AssemblyIdentities<'a>, String> {
    let pages_root_id = output.new_object_id();
    let output_page_ids = (0..inputs.pages.len())
        .map(|_| output.new_object_id())
        .collect::<Vec<_>>();
    let mut tagged = TaggedOutput::new(output);
    if !inputs.selected_sources.is_empty() {
        // Only retained output needs to preserve existing keys alongside new ones.
        for page in &inputs.pages {
            let overlay = &inputs.overlays[page.overlay_index];
            tagged.reserve_page_keys(&overlay.doc, page.overlay_page_id)?;
            if let Some(imported) = &page.imported {
                tagged.reserve_page_keys(&imported.source.doc, imported.source_page_id)?;
            }
        }
    }

    let source_imports =
        graph_import::reserve_source_imports(&inputs.pages, &output_page_ids, output)?;

    Ok(AssemblyIdentities {
        pages_root_id,
        output_page_ids,
        tagged,
        source_imports,
    })
}

#[cfg(test)]
pub(super) fn assemble_prepared_output_pages(
    parsed: &std::collections::BTreeMap<String, ParsedPdf>,
    output_pages: &[OutputPage<'_>],
) -> Result<Vec<u8>, String> {
    assemble_validated_output_pages(validate_assembly_inputs(parsed, output_pages)?)
}

pub(super) fn assemble_validated_output_pages(
    inputs: ValidatedAssemblyInputs<'_>,
) -> Result<Vec<u8>, String> {
    let mut output = assemble_page_graph(inputs)?;
    let mut bytes = Vec::new();
    output.save_modern(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn assemble_page_graph(inputs: ValidatedAssemblyInputs<'_>) -> Result<Document, String> {
    let mut output = Document::with_version("1.7");
    let AssemblyIdentities {
        pages_root_id,
        output_page_ids,
        mut tagged,
        mut source_imports,
    } = reserve_assembly_identities(&inputs, &mut output)?;

    // Clone the retained source catalog before page graphs so cycles and
    // references to selected pages can be remapped consistently.
    let retained_catalog_id =
        if let Some((&first_source_key, &source)) = inputs.selected_sources.iter().next() {
            let source_catalog = supported_source_catalog(&source.doc)?;
            let source_import = source_imports
                .get_mut(first_source_key)
                .expect("validated source has an import plan");
            let mut catalog = Dictionary::new();
            for (key, value) in retained_catalog_entries(source_catalog) {
                let mut cloner = source_import.cloner(&mut output, pages_root_id);
                catalog.set(key.clone(), cloner.clone_object(value, None)?);
            }
            catalog.set("Type", "Catalog");
            catalog.set("Pages", pages_root_id);
            Some(output.add_object(catalog))
        } else {
            None
        };

    let mut overlays: Vec<_> = inputs.overlays.iter().map(TaggedOverlay::new).collect();
    for (page, output_id) in inputs.pages.iter().zip(&output_page_ids) {
        let overlay = &mut overlays[page.overlay_index];
        let overlay_page_id = page.overlay_page_id;
        let page = match &page.imported {
            Some(imported) => {
                let source = imported.source;
                let page_dict = source
                    .doc
                    .get_dictionary(imported.source_page_id)
                    .map_err(|e| e.to_string())?;
                let tags = tagged.prepare_page(overlay, overlay_page_id)?;
                let mut cloner = source_imports
                    .get_mut(imported.source_key)
                    .expect("validated source has an import plan")
                    .cloner(&mut output, pages_root_id);
                let mut page = cloner.clone_page(page_dict, *output_id)?;
                drop(cloner);
                let form_id = add_overlay_form(
                    &mut output,
                    &mut page,
                    overlay.pdf,
                    overlay_page_id,
                    imported.display_to_source,
                    imported.clip,
                    tags.as_ref().map(|tags| tags.output_key),
                )?;
                if let Some(tags) = tags {
                    tagged.append_page(&mut output, tags, *output_id, Some(form_id))?;
                }
                page
            }
            None => {
                let overlay_page = overlay
                    .pdf
                    .doc
                    .get_dictionary(overlay_page_id)
                    .map_err(|e| e.to_string())?;
                let mut cloned_objects = std::collections::HashMap::new();
                let mut cloner = GraphCloner::new(
                    overlay.pdf,
                    &mut output,
                    None,
                    &mut cloned_objects,
                    pages_root_id,
                );
                let mut page = cloner.clone_page(overlay_page, *output_id)?;
                drop(cloner);
                if let Some(tags) = tagged.prepare_page(overlay, overlay_page_id)? {
                    page.set("StructParents", tags.output_key);
                    tagged.append_page(&mut output, tags, *output_id, None)?;
                }
                page
            }
        };
        output.objects.insert(*output_id, Object::Dictionary(page));
    }

    output.objects.insert(pages_root_id, Object::Dictionary(lopdf::dictionary! {
        "Type" => "Pages", "Kids" => output_page_ids.iter().copied().map(Object::Reference).collect::<Vec<_>>(),
        "Count" => output_page_ids.len() as i64,
    }));
    let catalog_id = retained_catalog_id.unwrap_or_else(|| {
        output.add_object(lopdf::dictionary! {"Type" => "Catalog", "Pages" => pages_root_id})
    });
    finish_page_graph(output, catalog_id, tagged)
}

fn finish_page_graph(
    mut output: Document,
    catalog_id: ObjectId,
    tagged: TaggedOutput,
) -> Result<Document, String> {
    if let Some((root_id, root)) = tagged.finish(&mut output) {
        output.objects.insert(root_id, Object::Dictionary(root));
        let catalog = output
            .get_object_mut(catalog_id)
            .map_err(|e| e.to_string())?
            .as_dict_mut()
            .map_err(|e| e.to_string())?;
        catalog.set("StructTreeRoot", root_id);
        catalog.set("MarkInfo", lopdf::dictionary! { "Marked" => true });
    }
    output.trailer.set("Root", catalog_id);
    if output.objects.len() > 2_000_000 {
        return Err("assembled PDF exceeds 2,000,000 reachable and structural objects".into());
    }
    Ok(output)
}

fn retained_catalog_entries(catalog: &Dictionary) -> impl Iterator<Item = (&Vec<u8>, &Object)> {
    catalog
        .iter()
        .filter(|(key, _)| !matches!(key.as_slice(), b"Type" | b"Pages"))
}

pub(super) fn catalog_is_page_tree_only(doc: &Document) -> Result<bool, String> {
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(|e| e.to_string())?
        .as_reference()
        .map_err(|e| e.to_string())?;
    let catalog = doc.get_dictionary(root).map_err(|e| e.to_string())?;
    Ok(catalog
        .iter()
        .all(|(key, _)| key == b"Type" || key == b"Pages" || key == b"Version"))
}

/// SDK-generated overlay PDFs carry a producer XMP metadata stream. It is
/// document-description metadata, not page paint; page grafting keeps all page
/// streams/resources and may omit this document-level record. Other catalog
/// entries can change painted output or carry page-indexed semantics.
fn overlay_catalog_is_graftable(doc: &Document) -> Result<bool, String> {
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(|e| e.to_string())?
        .as_reference()
        .map_err(|e| e.to_string())?;
    let catalog = doc.get_dictionary(root).map_err(|e| e.to_string())?;
    for (key, value) in catalog.iter() {
        match key.as_slice() {
            b"Type" | b"Pages" | b"Version" | b"Metadata" => {}
            b"StructTreeRoot" => {
                tagged_output::reject_unsupported_structure_root(obj_dict(doc, value)?)?
            }
            b"MarkInfo" => {
                let mark = obj_dict(doc, value)?;
                if mark
                    .iter()
                    .any(|(key, _)| key != b"Marked" && key != b"Suspects")
                {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

pub(super) fn supported_source_catalog(doc: &Document) -> Result<&Dictionary, String> {
    let catalog = doc.catalog().map_err(|e| e.to_string())?;
    for (key, value) in catalog.iter() {
        match key.as_slice() {
            b"Type" | b"Pages" | b"Version" | b"OCProperties" | b"Metadata" | b"OutputIntents"
            | b"Lang" | b"ViewerPreferences" | b"MarkInfo" => {}
            // MuPDF can put the producer string directly in a catalog /Info
            // dictionary. This literal has no page references to remap.
            b"Info" => {
                let info = value.as_dict().map_err(|e| e.to_string())?;
                if info.len() != 1 || !matches!(info.get(b"Producer"), Ok(Object::String(..))) {
                    return Err("unsupported source PDF catalog /Info dictionary".into());
                }
            }
            b"Names" => validate_catalog_names(doc, value)?,
            b"OpenAction" => validate_catalog_open_action(doc, value)?,
            b"PageMode" => {
                if !matches!(deref(doc, value)?, Object::Name(_)) {
                    return Err("source PDF catalog /PageMode must be a name".into());
                }
            }
            b"StructTreeRoot" => {
                let structure = obj_dict(doc, value)?;
                let nonempty_k = match structure.get(b"K") {
                    Ok(k) => match deref(doc, k)?.as_array() {
                        Ok(items) => !items.is_empty(),
                        Err(_) => true,
                    },
                    Err(_) => false,
                };
                if structure.has(b"ParentTree")
                    || structure.has(b"RoleMap")
                    || structure.has(b"ClassMap")
                    || nonempty_k
                {
                    return Err(
                        "source PDF has a nonempty structure tree that cannot be remapped safely"
                            .into(),
                    );
                }
            }
            _ => {
                return Err(format!(
                    "source PDF catalog key {:?} has page/document semantics that cannot be retained safely",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(catalog)
}

/// The single-source catalog copier can safely retain the /Dests name tree:
/// GraphCloner remaps selected page references and rejects dangling ones.
/// Other name-tree contexts (JavaScript, embedded files, etc.) need their own
/// merge/remapping policy and remain explicit admission errors.
fn validate_catalog_names(doc: &Document, value: &Object) -> Result<(), String> {
    let names = obj_dict(doc, value)?;
    if names.iter().any(|(key, _)| key != b"Dests") {
        return Err("source PDF catalog /Names contains an unsupported name-tree context".into());
    }
    if let Ok(dests) = names.get(b"Dests") {
        validate_destination_name_tree(doc, dests, &mut HashSet::new(), 0)?;
    }
    Ok(())
}

fn validate_destination_name_tree(
    doc: &Document,
    object: &Object,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("source PDF destination name tree nesting exceeds 64".into());
    }
    if let Object::Reference(id) = object
        && !seen.insert(*id)
    {
        return Err("cycle or repeated node in source PDF destination name tree".into());
    }
    let node = deref(doc, object)?
        .as_dict()
        .map_err(|e| format!("source PDF destination name-tree node is not a dictionary: {e}"))?;
    if node
        .iter()
        .any(|(key, _)| key != b"Names" && key != b"Kids" && key != b"Limits")
    {
        return Err("source PDF destination name tree has unsupported node entries".into());
    }
    let names = node.get(b"Names").ok();
    let kids = node.get(b"Kids").ok();
    if names.is_some() == kids.is_some() {
        return Err(
            "source PDF destination name-tree node must have exactly one of /Names or /Kids".into(),
        );
    }
    if let Some(names) = names {
        let names = deref(doc, names)?
            .as_array()
            .map_err(|e| format!("source PDF destination name-tree /Names is not an array: {e}"))?;
        if names.len() % 2 != 0 {
            return Err("source PDF destination name-tree /Names has an odd item count".into());
        }
        for pair in names.as_chunks::<2>().0 {
            let name = &pair[0];
            if !matches!(deref(doc, name)?, Object::String(_, _) | Object::Name(_)) {
                return Err("source PDF destination name-tree key is not a string or name".into());
            }
            validate_destination_value(doc, &pair[1])?;
        }
    } else if let Some(kids) = kids {
        let kids = deref(doc, kids)?
            .as_array()
            .map_err(|e| format!("source PDF destination name-tree /Kids is not an array: {e}"))?;
        for child in kids {
            validate_destination_name_tree(doc, child, seen, depth + 1)?;
        }
    }
    if let Ok(limits) = node.get(b"Limits") {
        let limits = deref(doc, limits)?.as_array().map_err(|e| {
            format!("source PDF destination name-tree /Limits is not an array: {e}")
        })?;
        if limits.len() != 2
            || limits
                .iter()
                .any(|value| !matches!(deref(doc, value), Ok(Object::String(_, _))))
        {
            return Err("source PDF destination name-tree /Limits must contain two strings".into());
        }
    }
    Ok(())
}

fn validate_destination_value(doc: &Document, value: &Object) -> Result<(), String> {
    let destination = match deref(doc, value)? {
        Object::Array(items) => items,
        Object::Dictionary(dict) => {
            if dict.iter().any(|(key, _)| key != b"D") {
                return Err("source PDF destination dictionary has unsupported entries".into());
            }
            deref(
                doc,
                dict.get(b"D")
                    .map_err(|e| format!("source PDF destination dictionary has no /D: {e}"))?,
            )?
            .as_array()
            .map_err(|e| format!("source PDF destination dictionary /D is not an array: {e}"))?
        }
        _ => {
            return Err(
                "source PDF named destination is not an array or destination dictionary".into(),
            );
        }
    };
    if destination.is_empty() || !matches!(destination.first(), Some(Object::Reference(_))) {
        return Err("source PDF destination array must begin with a page reference".into());
    }
    Ok(())
}

fn validate_catalog_open_action(doc: &Document, value: &Object) -> Result<(), String> {
    let action = obj_dict(doc, value).map_err(|_| {
        "source PDF catalog /OpenAction must be a supported /GoTo action".to_owned()
    })?;
    if action
        .iter()
        .any(|(key, _)| key != b"Type" && key != b"S" && key != b"D")
    {
        return Err("source PDF catalog /OpenAction has unsupported action entries".into());
    }
    if let Some(action_type) = action.get(b"Type").ok()
        && deref(doc, action_type)?.as_name().ok() != Some(b"Action".as_slice())
    {
        return Err("source PDF catalog /OpenAction /Type must be /Action".into());
    }
    let action_kind = action
        .get(b"S")
        .map_err(|e| format!("source PDF catalog /OpenAction has no /S action type: {e}"))?;
    if deref(doc, action_kind)?.as_name().ok() != Some(b"GoTo".as_slice()) {
        return Err("source PDF catalog /OpenAction must use /S /GoTo".into());
    }
    let destination = action
        .get(b"D")
        .map_err(|e| format!("source PDF catalog /OpenAction has no /D destination: {e}"))?;
    match deref(doc, destination)? {
        Object::Array(items) if !items.is_empty() => {
            if !matches!(items.first(), Some(Object::Reference(_))) {
                return Err(
                    "source PDF /OpenAction GoTo destination must begin with a page reference"
                        .into(),
                );
            }
        }
        Object::Name(_) | Object::String(_, _) => {}
        _ => {
            return Err(
                "source PDF /OpenAction GoTo /D must be a destination array or name".into(),
            );
        }
    }
    Ok(())
}

pub(super) fn add_overlay_form(
    target: &mut Document,
    page: &mut Dictionary,
    overlay_pdf: &ParsedPdf,
    overlay_page_id: ObjectId,
    display_to_source: [f64; 6],
    clip: [f64; 4],
    struct_parent_key: Option<i64>,
) -> Result<ObjectId, String> {
    let overlay = &overlay_pdf.doc;
    let overlay_page = overlay
        .get_dictionary(overlay_page_id)
        .map_err(|e| e.to_string())?;
    let geometry = page_geometry(overlay, overlay_page)?;
    let content = contents_bytes(overlay, overlay_page)?;
    let mut cloned_objects = std::collections::HashMap::new();
    let mut cloner = GraphCloner::new(overlay_pdf, target, None, &mut cloned_objects, (0, 0));
    let resources = match inherited_optional(overlay, overlay_page, b"Resources")? {
        Some(value) => cloner.clone_object(value, None)?,
        None => Object::Dictionary(Dictionary::new()),
    };
    let group = overlay_page
        .get(b"Group")
        .ok()
        .map(|v| cloner.clone_object(v, None))
        .transpose()?;
    drop(cloner);
    let mut form = Dictionary::new();
    form.set("Type", "XObject");
    form.set("Subtype", "Form");
    form.set("FormType", 1);
    form.set(
        "BBox",
        geometry
            .crop
            .iter()
            .map(|v| form_number(*v))
            .collect::<Result<Vec<_>, _>>()?,
    );
    form.set(
        "Matrix",
        geometry
            .page_to_display
            .iter()
            .map(|v| form_number(*v))
            .collect::<Result<Vec<_>, _>>()?,
    );
    form.set("Resources", resources);
    if let Some(key) = struct_parent_key {
        form.set("StructParents", key);
    }
    if let Some(group) = group {
        form.set("Group", group);
    }
    // contents_bytes decoded the SDK's page streams. Recompress the new
    // overlay Form, which can contain large compound ink paths.
    let mut overlay_form = Stream::new(form, content);
    overlay_form.compress().map_err(|e| e.to_string())?;
    let form_id = target.add_object(overlay_form);
    let mut resources = match page.get(b"Resources") {
        Ok(value) => obj_dict(target, value)?.clone(),
        Err(_) => Dictionary::new(),
    };
    let mut xobjects = resources
        .get(b"XObject")
        .ok()
        .map(|v| obj_dict(target, v).cloned())
        .transpose()?
        .unwrap_or_default();
    let mut name = b"SDOCXOverlay".to_vec();
    let mut suffix = 0;
    while xobjects.has(&name) {
        suffix += 1;
        name = format!("SDOCXOverlay{suffix}").into_bytes();
    }
    xobjects.set(name.clone(), form_id);
    resources.set("XObject", xobjects);
    page.set("Resources", resources);
    let command = format!(
        "n q {} {} {} {} re W n {} {} {} {} {} {} cm /{} Do Q\n",
        clip[0],
        clip[1],
        clip[2] - clip[0],
        clip[3] - clip[1],
        display_to_source[0],
        display_to_source[1],
        display_to_source[2],
        display_to_source[3],
        display_to_source[4],
        display_to_source[5],
        String::from_utf8_lossy(&name),
    );
    let depth = source_graphics_state_depth(&contents_bytes(target, page)?)?;
    let original = match page.get(b"Contents") {
        Ok(contents) => content_items(target, contents)?,
        Err(_) => Vec::new(),
    };
    let prefix_id = target.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
    let mut balance = Vec::with_capacity((depth + 2) * 2);
    balance.extend_from_slice(b"n\n");
    for _ in 0..=depth {
        balance.extend_from_slice(b"Q\n");
    }
    let balance_id = target.add_object(Stream::new(Dictionary::new(), balance));
    let content_id = target.add_object(Stream::new(Dictionary::new(), command.into_bytes()));
    let mut contents = vec![prefix_id.into()];
    contents.extend(original);
    contents.push(balance_id.into());
    contents.push(content_id.into());
    page.set("Contents", contents);
    Ok(form_id)
}
