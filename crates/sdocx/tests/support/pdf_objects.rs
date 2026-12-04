pub(crate) fn has_image_stream(pdf: &lopdf::Document) -> bool {
    pdf.objects
        .values()
        .filter_map(|object| object.as_stream().ok())
        .any(|stream| {
            stream
                .dict
                .get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .is_ok_and(|name| name == b"Image")
        })
}
