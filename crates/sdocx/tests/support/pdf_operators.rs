use lopdf::{Dictionary, Object};
use svgtypes::Transform;

pub(crate) fn number(value: &Object) -> f64 {
    f64::from(value.as_float().unwrap())
}

pub(crate) fn matrix(values: &[Object]) -> Transform {
    Transform::new(
        number(&values[0]),
        number(&values[1]),
        number(&values[2]),
        number(&values[3]),
        number(&values[4]),
        number(&values[5]),
    )
}

pub(crate) fn compose(left: Transform, right: Transform) -> Transform {
    Transform::new(
        left.a * right.a + left.c * right.b,
        left.b * right.a + left.d * right.b,
        left.a * right.c + left.c * right.d,
        left.b * right.c + left.d * right.d,
        left.a * right.e + left.c * right.f + left.e,
        left.b * right.e + left.d * right.f + left.f,
    )
}

pub(crate) fn dictionary<'a>(pdf: &'a lopdf::Document, object: &'a Object) -> &'a Dictionary {
    pdf.dereference(object).unwrap().1.as_dict().unwrap()
}

pub(crate) fn text_operands(operands: &[Object]) -> &[Object] {
    match operands {
        [Object::Array(values)] => values,
        [Object::String(..)] => operands,
        _ => panic!("expected a Tj string or TJ array, got {operands:?}"),
    }
}
