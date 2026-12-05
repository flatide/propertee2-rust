//! `null` is the empty object, written the way JSON writes it (spec v0.41.0; Java `JsonNullTest`,
//! propertee2-java 0.53.0). What a host can count on: [`Value::Null`] is an object with no
//! members, equal to `{}`, and only what writes a value out tells the two apart. It has no handle
//! of its own, so nothing can be written into it.

use propertee_core::value::format::{display, json, values_equal};
use propertee_core::value::json::parse;
use propertee_core::{Obj, Value};

fn holder() -> Value {
    let mut o = Obj::new();
    o.insert("a", Value::Null);
    o.insert("b", Value::empty_object());
    Value::object(o)
}

#[test]
fn is_an_empty_object() {
    assert!(Value::Null.is_object());
    assert!(Value::Null.object_view().is_some_and(|o| o.is_empty()));
    assert_eq!(Value::Null.type_name(), "object");
    assert!(values_equal(&Value::Null, &Value::empty_object()).unwrap());
    assert!(values_equal(&Value::empty_object(), &Value::Null).unwrap());
    assert!(values_equal(&Value::Null, &Value::Null).unwrap());
    assert!(!values_equal(&Value::Null, &Value::array(Vec::new())).unwrap());
    assert!(!values_equal(&Value::Null, &Value::Int(0)).unwrap());
    let mut one = Obj::new();
    one.insert("k", Value::Int(1));
    assert!(!values_equal(&Value::Null, &Value::object(one)).unwrap());
    // inside containers too
    let mut other = Obj::new();
    other.insert("a", Value::empty_object());
    other.insert("b", Value::Null);
    assert!(values_equal(&holder(), &Value::object(other)).unwrap());
}

#[test]
fn is_written_null() {
    assert_eq!(display(&Value::Null).unwrap(), "null");
    assert_eq!(json(&Value::Null).unwrap(), "null");
    assert_eq!(display(&holder()).unwrap(), r#"{ "a": null, "b": {} }"#);
    assert_eq!(json(&holder()).unwrap(), r#"{"a":null,"b":{}}"#);
}

#[test]
fn stays_null_across_copies() {
    assert!(matches!(Value::Null.deep_copy().unwrap(), Value::Null));
    assert!(matches!(Value::Null.materialize().unwrap(), Value::Null));
    let list = Value::array(vec![Value::Int(1), Value::Null]);
    let copied = list.deep_copy().unwrap();
    assert!(matches!(copied.array_ref().unwrap().get(1).unwrap(), Some(Value::Null)));
    let materialized = list.materialize().unwrap();
    assert!(matches!(materialized.array_ref().unwrap().get(1).unwrap(), Some(Value::Null)));
    assert!(matches!(parse("null").unwrap(), Value::Null));
}

#[test]
fn cannot_be_written_into() {
    // no handle: what takes an object reads a new empty one, and a write into that is not `null`'s
    assert!(Value::Null.as_object().is_none());
    let null = Value::Null;
    let view = null.object_view().unwrap();
    view.insert("a", Value::Int(1));
    assert!(null.object_view().is_some_and(|o| o.is_empty()));
    assert_eq!(display(&null).unwrap(), "null");
}
