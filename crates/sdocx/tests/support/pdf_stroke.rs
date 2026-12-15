use lopdf::{Document as PdfDocument, Object, content::Content};

pub(super) fn number(object: &Object) -> Option<f64> {
    object
        .as_float()
        .map(f64::from)
        .or_else(|_| object.as_i64().map(|value| value as f64))
        .ok()
}

fn point_matches(
    operation: &lopdf::content::Operation,
    operator: &str,
    point: [f64; 2],
    epsilon: f64,
) -> bool {
    operation.operator == operator
        && operation.operands.len() >= 2
        && number(&operation.operands[0]).is_some_and(|value| (value - point[0]).abs() <= epsilon)
        && number(&operation.operands[1]).is_some_and(|value| (value - point[1]).abs() <= epsilon)
}

fn starts_segment_or_ends_path(operator: &str) -> bool {
    let starts_segment = matches!(operator, "m" | "l" | "c" | "v" | "y" | "re");
    let ends_path = matches!(
        operator,
        "n" | "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"
    );
    starts_segment || ends_path
}

pub(super) fn content_has_stroke_segment(
    content: &Content,
    start: [f64; 2],
    end: [f64; 2],
    epsilon: f64,
) -> bool {
    let mut started = false;
    let mut completed = false;
    for operation in &content.operations {
        if point_matches(operation, "m", start, epsilon) {
            started = true;
            completed = false;
        } else if started && point_matches(operation, "l", end, epsilon) {
            completed = true;
        } else if completed && operation.operator == "S" {
            return true;
        } else if starts_segment_or_ends_path(&operation.operator) {
            started = false;
            completed = false;
        }
    }
    false
}

pub(super) fn page_has_stroke_segment(
    pdf: &PdfDocument,
    page_number: u32,
    start: [f64; 2],
    end: [f64; 2],
    epsilon: f64,
) -> bool {
    pdf.get_pages()
        .get(&page_number)
        .copied()
        .and_then(|page_id| pdf.get_page_content(page_id).ok())
        .and_then(|bytes| Content::decode(&bytes).ok())
        .is_some_and(|content| content_has_stroke_segment(&content, start, end, epsilon))
}
