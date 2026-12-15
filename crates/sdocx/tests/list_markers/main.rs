#[path = "../support/list_marker.rs"]
mod list_marker;
#[cfg(feature = "pdf")]
#[path = "../support/pdf_geometry.rs"]
mod pdf_geometry;
#[cfg(feature = "pdf")]
#[path = "../support/pdf_objects.rs"]
mod pdf_objects;
#[path = "../support/render_page.rs"]
mod render_page;
#[path = "../support/svg_geometry.rs"]
mod svg_geometry;
#[path = "../support/text_fixture.rs"]
mod text_fixture;

mod empty_marker_caret;
mod flow_marker_layout;
mod numbered_list_markers;
mod vector_checkbox_markers;
mod vector_list_markers;
