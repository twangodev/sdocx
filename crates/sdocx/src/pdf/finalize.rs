use super::{PdfError, ink_field};

pub(super) fn finalize_generated_pdf(
    bytes: Vec<u8>,
    retained_text: bool,
    has_airbrush: bool,
    fields: &[ink_field::PdfInkField<'_>],
) -> Result<GeneratedPdf, PdfError> {
    let mut pdf = GeneratedPdf {
        bytes,
        document: None,
    };
    if retained_text {
        pdf.rewrite(
            "nested ActualText normalization",
            flatten_nested_actual_text,
        )?;
    }
    if has_airbrush {
        pdf.rewrite("PDF function deduplication", |document| {
            Ok(deduplicate_exponential_functions(document))
        })?;
    }
    if !fields.is_empty() {
        pdf.rewrite("native ink PDF replacement", |document| {
            ink_field::replace_markers_in_document(document, fields)?;
            Ok(true)
        })?;
    }
    Ok(pdf)
}

pub(super) struct GeneratedPdf {
    pub(super) bytes: Vec<u8>,
    document: Option<lopdf::Document>,
}

impl GeneratedPdf {
    pub(super) fn take_document(&mut self) -> lopdf::Result<lopdf::Document> {
        match self.document.take() {
            Some(document) => Ok(document),
            None => lopdf::Document::load_mem(&self.bytes),
        }
    }

    pub(super) fn serialize(&mut self, mut document: lopdf::Document) -> std::io::Result<()> {
        self.bytes.clear();
        document.save_to(&mut self.bytes)
    }

    fn rewrite(
        &mut self,
        stage: &str,
        rewrite: impl FnOnce(&mut lopdf::Document) -> Result<bool, String>,
    ) -> Result<(), PdfError> {
        let failure = |error| PdfError::Conversion(format!("{stage} failed: {error}"));
        let mut document = self
            .take_document()
            .map_err(|error| failure(error.to_string()))?;
        if rewrite(&mut document).map_err(failure)? {
            // Keep the serialized graph authoritative after edits. A reload can
            // change object allocation, even with classic xrefs when deduplication
            // removes the highest object. An unchanged pass can share its graph.
            self.serialize(document)
                .map_err(|error| failure(error.to_string()))?;
        } else {
            self.document = Some(document);
        }
        Ok(())
    }
}

// Krilla emits a separate, immutable exponential function for every gradient
// stop. AirBrush's many hard-edge masks repeat only a handful of these.
pub(super) fn deduplicate_exponential_functions(doc: &mut lopdf::Document) -> bool {
    use lopdf::{Object, ObjectId};
    use std::collections::HashMap;

    fn number(value: &Object) -> bool {
        matches!(value, Object::Integer(_) | Object::Real(_))
    }
    fn candidate(value: &Object) -> bool {
        let Object::Dictionary(dict) = value else {
            return false;
        };
        if dict.len() != 6 || dict.get(b"FunctionType").ok() != Some(&Object::Integer(2)) {
            return false;
        }
        if !dict.get(b"N").is_ok_and(number) {
            return false;
        }
        [b"Domain".as_slice(), b"Range", b"C0", b"C1"].iter().all(
            |key| matches!(dict.get(key), Ok(Object::Array(values)) if values.iter().all(number)),
        )
    }
    fn replace(value: &mut Object, redirects: &HashMap<ObjectId, ObjectId>) {
        match value {
            Object::Reference(id) => {
                if let Some(replacement) = redirects.get(id) {
                    *id = *replacement;
                }
            }
            Object::Array(values) => {
                for value in values {
                    replace(value, redirects);
                }
            }
            Object::Dictionary(dict) => {
                for (_, value) in dict.iter_mut() {
                    replace(value, redirects);
                }
            }
            Object::Stream(stream) => {
                for (_, value) in stream.dict.iter_mut() {
                    replace(value, redirects);
                }
            }
            _ => {}
        }
    }
    let mut canonical: HashMap<String, (ObjectId, Object)> = HashMap::new();
    let mut redirects = HashMap::new();
    for (&id, value) in &doc.objects {
        if !candidate(value) {
            continue;
        }
        let key = format!("{value:?}");
        if let Some((first, original)) = canonical.get(&key) {
            if original == value {
                redirects.insert(id, *first);
            }
        } else {
            canonical.insert(key, (id, value.clone()));
        }
    }
    if redirects.is_empty() {
        return false;
    }
    for value in doc.objects.values_mut() {
        replace(value, &redirects);
    }
    for (_, value) in doc.trailer.iter_mut() {
        replace(value, &redirects);
    }
    for id in redirects.keys() {
        doc.objects.remove(id);
    }
    true
}

/// Keep the source text from an outer tagged text block authoritative. Krilla
/// may emit nested ActualText spans for glyph mapping conflicts; several PDF
/// extractors concatenate those replacements with the enclosing replacement.
/// This only visits generated page content from SDK exports that retained text.
pub(super) fn flatten_nested_actual_text(document: &mut lopdf::Document) -> Result<bool, String> {
    use lopdf::content::Content;

    let pages = document.get_pages().values().copied().collect::<Vec<_>>();
    let mut changed = false;
    for page_id in pages {
        let raw_content = document
            .get_page_content(page_id)
            .map_err(|error| error.to_string())?;
        let mut content = Content::decode(&raw_content).map_err(|error| error.to_string())?;
        if flatten_nested_actual_text_content(document, page_id, &mut content)? > 0 {
            let encoded = content.encode().map_err(|error| error.to_string())?;
            document
                .change_page_content(page_id, encoded)
                .map_err(|error| error.to_string())?;
            changed = true;
        }
    }
    Ok(changed)
}

pub(super) fn flatten_nested_actual_text_content(
    document: &lopdf::Document,
    page_id: lopdf::ObjectId,
    content: &mut lopdf::content::Content,
) -> Result<usize, String> {
    use lopdf::Object;

    let mut stack = Vec::new();
    let mut active_actual_text = 0usize;
    let mut replacements_removed = 0;
    for operation in &mut content.operations {
        match operation.operator.as_str() {
            "BDC" => {
                let resolved = operation
                    .operands
                    .get(1)
                    .and_then(|properties| content_properties(document, page_id, properties));
                let has_actual_text = resolved
                    .as_ref()
                    .is_some_and(|properties| properties.has(b"ActualText"));
                if has_actual_text && active_actual_text > 0 {
                    let mut dictionary = resolved.unwrap().clone();
                    let operand = operation
                        .operands
                        .get_mut(1)
                        .ok_or_else(|| "BDC has no property operand".to_owned())?;
                    dictionary.remove(b"ActualText");
                    *operand = Object::Dictionary(dictionary);
                    replacements_removed += 1;
                    stack.push(false);
                } else {
                    if has_actual_text {
                        active_actual_text += 1;
                    }
                    stack.push(has_actual_text);
                }
            }
            "BMC" => stack.push(false),
            "EMC" => {
                let Some(owns_actual_text) = stack.pop() else {
                    return Err("unbalanced EMC in page content".into());
                };
                if owns_actual_text {
                    active_actual_text -= 1;
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("unclosed marked-content sequence in page content".into());
    }
    Ok(replacements_removed)
}

pub(super) fn content_properties<'a>(
    document: &'a lopdf::Document,
    page_id: lopdf::ObjectId,
    properties: &'a lopdf::Object,
) -> Option<&'a lopdf::Dictionary> {
    use lopdf::Object;

    fn dictionary<'a>(
        document: &'a lopdf::Document,
        object: &'a Object,
    ) -> Option<&'a lopdf::Dictionary> {
        match object {
            Object::Dictionary(dictionary) => Some(dictionary),
            Object::Reference(id) => document.get_dictionary(*id).ok(),
            _ => None,
        }
    }

    match properties {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Name(name) => {
            let (direct, inherited) = document.get_page_resources(page_id).ok()?;
            let resources = direct.or_else(|| {
                inherited
                    .iter()
                    .find_map(|id| document.get_dictionary(*id).ok())
            })?;
            let properties = dictionary(document, resources.get(b"Properties").ok()?)?;
            dictionary(document, properties.get(name).ok()?)
        }
        _ => None,
    }
}
