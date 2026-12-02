//! Vectors for retrieval (blueprint stage 7): an embedding kept in an ordinary column as a
//! BLOB of little-endian 32-bit floats, so the file stays SQLite's; these functions are
//! phai-sql's own (SQLite has none), like COLLATE THAI.
//!
//! - `vec_f32(x)`: the BLOB, from a BLOB (checked) or a JSON array of numbers.
//! - `vec_to_json(v)`: the vector as a JSON array.
//! - `vec_length(v)`: how many numbers.
//! - `vec_dot(a, b)`, `vec_distance_l2(a, b)`, `vec_distance_cosine(a, b)` (1 - cosine; NULL
//!   when either has no length): sums kept in f64.
//! - `vec_normalize(v)`: the vector scaled to length 1 (as a BLOB).
//!
//! A NULL argument gives NULL. Vectors of different lengths, a BLOB not of 4-byte floats, or a
//! number that isn't finite are errors.

use crate::error::{Error, Result};
use crate::value::Value;

fn err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

pub(crate) fn is_vec(name: &str) -> bool {
    matches!(name, "vec_f32" | "vec_to_json" | "vec_length" | "vec_dot" | "vec_distance_l2" | "vec_distance_cosine" | "vec_normalize")
}

/// How many arguments each takes.
pub(crate) fn arity_ok(name: &str, n: usize) -> bool {
    match name {
        "vec_f32" | "vec_to_json" | "vec_length" | "vec_normalize" => n == 1,
        _ => n == 2,
    }
}

/// A vector from a value: None for NULL.
fn read(name: &str, v: &Value) -> Result<Option<Vec<f32>>> {
    let out: Vec<f32> = match v {
        Value::Null => return Ok(None),
        Value::Blob(b) => {
            if b.len() % 4 != 0 {
                return Err(err(format!("{name}(): a vector BLOB must hold 4-byte floats ({} bytes)", b.len())));
            }
            b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
        }
        Value::Text(t) => {
            let s = t.trim();
            let inner = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')).ok_or_else(|| err(format!("{name}(): a vector as text must be a JSON array of numbers")))?;
            if inner.trim().is_empty() {
                Vec::new()
            } else {
                inner
                    .split(',')
                    .map(|x| x.trim().parse::<f64>().map(|f| f as f32).map_err(|_| err(format!("{name}(): not a number in the vector: {}", x.trim()))))
                    .collect::<Result<_>>()?
            }
        }
        _ => return Err(err(format!("{name}(): a vector must be a BLOB or a JSON array"))),
    };
    if out.iter().any(|f| !f.is_finite()) {
        return Err(err(format!("{name}(): a vector's numbers must be finite")));
    }
    Ok(Some(out))
}

fn blob(v: &[f32]) -> Value {
    let mut b = Vec::with_capacity(v.len() * 4);
    for f in v {
        b.extend_from_slice(&f.to_le_bytes());
    }
    Value::Blob(b)
}

/// Sums of products over two vectors, four lanes at a time (in f64, so the order of a long
/// sum moves the result as little as it can).
fn dot(a: &[f32], b: &[f32]) -> f64 {
    let mut s = [0f64; 4];
    let (ca, cb) = (a.chunks_exact(4), b.chunks_exact(4));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for k in 0..4 {
            s[k] += f64::from(x[k]) * f64::from(y[k]);
        }
    }
    let mut t = (s[0] + s[1]) + (s[2] + s[3]);
    for (x, y) in ra.iter().zip(rb) {
        t += f64::from(*x) * f64::from(*y);
    }
    t
}

fn l2(a: &[f32], b: &[f32]) -> f64 {
    let mut s = [0f64; 4];
    let (ca, cb) = (a.chunks_exact(4), b.chunks_exact(4));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for k in 0..4 {
            let d = f64::from(x[k]) - f64::from(y[k]);
            s[k] += d * d;
        }
    }
    let mut t = (s[0] + s[1]) + (s[2] + s[3]);
    for (x, y) in ra.iter().zip(rb) {
        let d = f64::from(*x) - f64::from(*y);
        t += d * d;
    }
    t.sqrt()
}

pub(crate) fn call(name: &str, a: &[&Value]) -> Result<Value> {
    if !arity_ok(name, a.len()) {
        return Err(err(format!("wrong number of arguments to function {name}()")));
    }
    let Some(x) = read(name, a[0])? else { return Ok(Value::Null) };
    match name {
        "vec_f32" => return Ok(blob(&x)),
        "vec_length" => return Ok(Value::Integer(x.len() as i64)),
        "vec_to_json" => {
            let parts: Vec<String> = x.iter().map(|f| format!("{f:?}")).collect();
            return Ok(Value::Text(format!("[{}]", parts.join(","))));
        }
        "vec_normalize" => {
            let n = dot(&x, &x).sqrt();
            if n == 0.0 {
                return Ok(Value::Null);
            }
            let v: Vec<f32> = x.iter().map(|f| (f64::from(*f) / n) as f32).collect();
            return Ok(blob(&v));
        }
        _ => {}
    }
    let Some(y) = read(name, a[1])? else { return Ok(Value::Null) };
    if x.len() != y.len() {
        return Err(err(format!("{name}(): vectors of different lengths ({} and {})", x.len(), y.len())));
    }
    Ok(match name {
        "vec_dot" => Value::Real(dot(&x, &y)),
        "vec_distance_l2" => Value::Real(l2(&x, &y)),
        "vec_distance_cosine" => {
            let (na, nb) = (dot(&x, &x), dot(&y, &y));
            if na == 0.0 || nb == 0.0 {
                Value::Null
            } else {
                Value::Real(1.0 - dot(&x, &y) / (na.sqrt() * nb.sqrt()))
            }
        }
        _ => Value::Null,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_and_shapes() {
        let a = Value::Text("[1, 2, 3, 4, 5]".into());
        let b = Value::Text("[5, 4, 3, 2, 1]".into());
        assert_eq!(call("vec_dot", &[&a, &b]).unwrap(), Value::Real(35.0));
        assert_eq!(call("vec_length", &[&a]).unwrap(), Value::Integer(5));
        let Value::Real(l) = call("vec_distance_l2", &[&a, &b]).unwrap() else { panic!() };
        assert!((l - 40f64.sqrt()).abs() < 1e-12);
        let Value::Real(c) = call("vec_distance_cosine", &[&a, &a]).unwrap() else { panic!() };
        assert!(c.abs() < 1e-12);
        let blob_a = call("vec_f32", &[&a]).unwrap();
        assert_eq!(call("vec_to_json", &[&blob_a]).unwrap(), Value::Text("[1.0,2.0,3.0,4.0,5.0]".into()));
        assert!(call("vec_dot", &[&a, &Value::Text("[1]".into())]).is_err());
        assert_eq!(call("vec_dot", &[&a, &Value::Null]).unwrap(), Value::Null);
        assert_eq!(call("vec_distance_cosine", &[&Value::Text("[0,0]".into()), &Value::Text("[1,0]".into())]).unwrap(), Value::Null);
    }
}
