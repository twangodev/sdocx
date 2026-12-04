use crate::{Color, RichTextTableCell, TableStyle};

use super::super::RenderTheme;

#[derive(Clone, Copy)]
pub(in crate::render) struct CellFill {
    pub color: Color,
    pub opacity: f64,
}

impl CellFill {
    pub fn resolve(
        style: &TableStyle,
        row_index: u32,
        cell: &RichTextTableCell,
        theme: RenderTheme,
    ) -> Self {
        let argb = selected_argb(style, row_index, cell, true);
        Self {
            color: theme.span_color(super::super::argb_rgb(argb)),
            opacity: f64::from(argb >> 24) / 255.0,
        }
    }

    pub fn theme(self, theme: RenderTheme) -> RenderTheme {
        theme.on_surface(self.color, self.opacity)
    }
}

fn selected_argb(
    style: &TableStyle,
    row_index: u32,
    cell: &RichTextTableCell,
    honor_heading: bool,
) -> u32 {
    let heading = (style.heading_row_enabled && row_index == 0)
        || (style.heading_column_enabled && cell.column_index == 0);
    if cell.has_own_background_color && !(heading && honor_heading) {
        cell.background_color
    } else if heading {
        style.heading_background_color.unwrap_or(0)
    } else {
        style.default_cell_background_color.unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::table::tests::grid;

    #[test]
    fn heading_fill_overrides_owned_colors_only_when_requested() {
        let mut table = grid(&[10.0; 3], &[20.0; 3]);
        table.style.heading_row_enabled = true;
        table.style.heading_column_enabled = true;
        table.style.heading_background_color = Some(0xff223344);
        table.style.default_cell_background_color = Some(0xff667788);
        for (row, column, color, owned, without_heading, with_heading) in [
            (0, 0, 0xff102030, true, 0xff102030, 0xff223344),
            (0, 1, 0, false, 0xff223344, 0xff223344),
            (1, 0, 0x00123456, false, 0xff223344, 0xff223344),
            (1, 1, 0xffffffff, true, 0xffffffff, 0xffffffff),
            (1, 2, 0xff000000, false, 0xff667788, 0xff667788),
            (2, 2, 0, true, 0, 0),
        ] {
            let cell = &mut table.rows[row].cells[column];
            cell.background_color = color;
            cell.has_own_background_color = owned;
            assert_eq!(
                selected_argb(&table.style, row as u32, cell, false),
                without_heading
            );
            assert_eq!(
                selected_argb(&table.style, row as u32, cell, true),
                with_heading
            );
        }
    }
}
