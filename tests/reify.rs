//! Round-trip tests for `spytial::reify` — the inverse of `export`.
//!
//! Two oracles per case:
//!   * **R-eq**       `v == from_datum(export(v))`               (exact value)
//!   * **R-inspect**  `format!("{:?}", v) == replit(export(v))`  (Debug parity)
//!
//! Scope is everything-but-pointer-cycles: primitives, Option, sequences,
//! tuples, structs (named/tuple/newtype/unit), enums (all variant shapes),
//! maps, and arena/index "graphs" (cycles encoded as `usize` indices).

use std::collections::HashMap;
use std::fmt::Debug;

use serde::{Deserialize, Serialize};
use spytial::{export_json_instance, from_datum, replit};

/// R-eq only (use for types whose `{:?}` is order-sensitive, e.g. HashMap).
fn eq_roundtrip<T>(v: T)
where
    T: Serialize + serde::de::DeserializeOwned + Debug + PartialEq,
{
    let di = export_json_instance(&v);
    let back: T = from_datum(&di).unwrap_or_else(|e| panic!("from_datum failed: {e}"));
    assert_eq!(v, back, "R-eq round-trip mismatch");
}

/// R-eq + R-inspect.
fn full_roundtrip<T>(v: T)
where
    T: Serialize + serde::de::DeserializeOwned + Debug + PartialEq,
{
    let di = export_json_instance(&v);
    let back: T = from_datum(&di).unwrap_or_else(|e| panic!("from_datum failed: {e}"));
    assert_eq!(v, back, "R-eq round-trip mismatch");
    let printed = replit::<T>(&di).unwrap_or_else(|e| panic!("replit failed: {e}"));
    assert_eq!(
        format!("{:?}", v),
        printed,
        "R-inspect ({{:?}}) parity mismatch"
    );
}

#[test]
fn primitives() {
    full_roundtrip(42_i32);
    full_roundtrip(-7_i64);
    full_roundtrip(255_u8);
    full_roundtrip(true);
    full_roundtrip(false);
    full_roundtrip('z');
    full_roundtrip("hello".to_string());
    full_roundtrip(String::new());
}

#[test]
fn self_describing_numbers_keep_their_width() {
    use serde_value::Value::*;
    full_roundtrip(vec![
        I8(-3),
        I16(-3),
        I32(-3),
        I64(-3),
        U8(7),
        U16(7),
        U32(7),
        U64(7),
        F32(0.1),
        F64(0.1),
    ]);
}

#[test]
fn floats_canonicalize() {
    // Even whole-number floats: label is "3", parse -> 3.0_f64, Debug -> "3.0",
    // which matches the original's Debug.
    full_roundtrip(3.0_f64);
    full_roundtrip(3.5_f64);
    full_roundtrip(-0.25_f32);
    full_roundtrip(f64::INFINITY);
}

#[test]
fn options() {
    full_roundtrip(Some(5_i32));
    full_roundtrip(Option::<i32>::None);
    full_roundtrip(Some("x".to_string()));
}

#[test]
fn sequences_and_tuples() {
    full_roundtrip(vec![1_i32, 2, 3]);
    full_roundtrip(Vec::<i32>::new());
    full_roundtrip((1_i32, "x".to_string(), true));
    full_roundtrip(vec![vec![1_i32], vec![], vec![2, 3]]);
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Line {
    start: Point,
    end: Point,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Pair(i32, i32);

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Meters(f64);

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Unit;

#[test]
fn self_describing_newtypes_keep_each_wrapper() {
    use serde_value::Value::{Bool, Newtype};
    full_roundtrip(Newtype(Box::new(Newtype(Box::new(Bool(true))))));
}

#[test]
fn structs() {
    full_roundtrip(Point { x: 1, y: 2 });
    full_roundtrip(Line {
        start: Point { x: 1, y: 2 },
        end: Point { x: 3, y: 4 },
    });
    full_roundtrip(Pair(3, 4));
    full_roundtrip(Meters(2.5));
    full_roundtrip(Unit);
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum Shape {
    Empty,
    Radius(f64),
    Offset(i32, i32),
    Rect { w: i32, h: i32 },
}

#[test]
fn enums_all_variant_shapes() {
    full_roundtrip(Shape::Empty);
    full_roundtrip(Shape::Radius(1.5));
    full_roundtrip(Shape::Offset(2, 3));
    full_roundtrip(Shape::Rect { w: 10, h: 5 });
    full_roundtrip(vec![
        Shape::Empty,
        Shape::Radius(2.0),
        Shape::Rect { w: 1, h: 1 },
    ]);
}

#[test]
fn maps_eq_only() {
    // {:?} for HashMap is iteration-order-dependent, so only R-eq applies.
    let mut m = HashMap::new();
    m.insert("a".to_string(), 1_i32);
    m.insert("b".to_string(), 2);
    m.insert("c".to_string(), 3);
    eq_roundtrip(m);
}

// --- The headline: cyclic *graphs* via arena/index encoding ---
//
// A graph cycle is expressed as a `usize` index, so the *data* is acyclic and
// round-trips through plain serde with full {:?} parity. No pointer cycles.

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct GraphNode {
    val: i32,
    next: Option<usize>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Graph {
    nodes: Vec<GraphNode>,
    root: usize,
}

#[test]
fn arena_graph_with_index_cycles() {
    // node 0 -> node 1 -> node 0  (a 2-cycle, encoded as indices)
    let g = Graph {
        nodes: vec![
            GraphNode {
                val: 1,
                next: Some(1),
            },
            GraphNode {
                val: 2,
                next: Some(0),
            },
        ],
        root: 0,
    };
    full_roundtrip(g);

    // a self-loop: node 0 -> node 0
    let g2 = Graph {
        nodes: vec![GraphNode {
            val: 42,
            next: Some(0),
        }],
        root: 0,
    };
    full_roundtrip(g2);
}

#[test]
fn explicit_root() {
    // from_datum_root lets callers start from a chosen atom id; atom0 is the root.
    let v = Point { x: 7, y: 8 };
    let di = export_json_instance(&v);
    let back: Point = spytial::from_datum_root(&di, "atom0").unwrap();
    assert_eq!(v, back);
}

#[test]
fn nested_options_round_trip() {
    full_roundtrip(Some(Option::<i32>::None)); // Some(None) — was the bug
    full_roundtrip(Option::<i32>::None); // None
    full_roundtrip(Some(Some(5_i32)));
    full_roundtrip(Some(Some(Option::<i32>::None))); // Some(Some(None))
    full_roundtrip(vec![Some(Some(1_i32)), Some(None), None]);
}

#[test]
fn untagged_boolean_and_optional_boolean_round_trip() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(untagged)]
    enum Reading {
        Bare(bool),
        Wrapped(Option<bool>),
    }

    full_roundtrip(Reading::Bare(true));
    full_roundtrip(Reading::Wrapped(Some(true)));
}

#[test]
fn an_option_requires_an_option_atom() {
    let datum = export_json_instance(&true);
    assert!(from_datum::<Option<bool>>(&datum).is_err());
}

#[test]
fn colliding_relation_names_round_trip() {
    // Relations are keyed by source type and name, so same-named edges from
    // different types are separate records of one name (`Person.name`,
    // `Company.name`; issue #79, split since spytial-core 6.0). Reify buckets
    // tuples by source atom and relation name, so round-trips must be
    // unaffected — including a field named like a built-in relation of
    // different arity (`idx`), which now gets its own record beside
    // `sequence.idx`. Variant fields live on payload atoms. A user field may
    // have the same name as a built-in relation.

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Person {
        name: String,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Company {
        name: String,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct BothNames {
        p: Person,
        c: Company,
    }
    full_roundtrip(BothNames {
        p: Person { name: "Ada".into() },
        c: Company {
            name: "Acme".into(),
        },
    });

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct HasIdx {
        idx: u32,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct MixedArity {
        a: HasIdx,
        b: Vec<u32>,
    }
    full_roundtrip(MixedArity {
        a: HasIdx { idx: 9 },
        b: vec![10, 11],
    });

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Meters(f64);
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct HasValue {
        value: u32,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct ValueCollision {
        a: HasValue,
        b: Meters,
    }
    full_roundtrip(ValueCollision {
        a: HasValue { value: 7 },
        b: Meters(1.5),
    });

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum Payload {
        Positional(u32, u32),
        Named { idx: u32 },
    }
    full_roundtrip(vec![Payload::Named { idx: 9 }, Payload::Positional(10, 11)]);

    // Dots from `#[serde(rename)]` must not make two (source type, name)
    // pairs share a record: type `A.B` + field `c` and type `A` + field `B.c`
    // would both be id `A.B.c` without escaping, and the second's tuples would
    // be filed under the first's name, where `from_datum` cannot find them.
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(rename = "A.B")]
    struct DottedType {
        c: u8,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(rename = "A")]
    struct DottedField {
        #[serde(rename = "B.c")]
        b_c: u8,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct DotCollision {
        x: DottedType,
        y: DottedField,
    }
    full_roundtrip(DotCollision {
        x: DottedType { c: 1 },
        y: DottedField { b_c: 2 },
    });
}

#[test]
fn self_describing_representations_round_trip() {
    // `flatten`, `untagged` and the tagged enum forms buffer a value before
    // they know its type, so they reach `deserialize_any` instead of following
    // `T`. They used to fail outright. The externally tagged enum below is the
    // demanding one: its atom is reached through the flattened parent, so it
    // has to be told apart from a plain struct atom by nothing but its label.

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Inner {
        y: i32,
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum External {
        Unit,
        Newtype(i32),
        Tuple(i32, i32),
        Struct { w: i32 },
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Flat {
        x: i32,
        #[serde(flatten)]
        rest: Inner,
        e: External,
    }

    for e in [
        External::Unit,
        External::Newtype(3),
        External::Tuple(3, 4),
        External::Struct { w: 5 },
    ] {
        full_roundtrip(Flat {
            x: 1,
            rest: Inner { y: 2 },
            e,
        });
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(tag = "kind")]
    enum Internally {
        Struct { v: i32 },
        Unit,
    }
    full_roundtrip(Internally::Struct { v: 1 });
    full_roundtrip(Internally::Unit);

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(tag = "t", content = "c")]
    enum Adjacently {
        Newtype(i32),
        Unit,
    }
    full_roundtrip(Adjacently::Newtype(1));
    full_roundtrip(Adjacently::Unit);

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    #[serde(untagged)]
    enum Untagged {
        Struct { q: i32 },
        Number(i32),
        Text(String),
        Nothing,
    }
    full_roundtrip(Untagged::Struct { q: 1 });
    full_roundtrip(Untagged::Number(7));
    full_roundtrip(Untagged::Text("s".into()));
    full_roundtrip(Untagged::Nothing);
}

#[test]
fn user_type_names_cannot_alias_the_formats_atom_types() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename = "map")]
    struct NamedMap {
        ready: bool,
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename = "rust$map")]
    struct Prefixed {
        count: u8,
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename = "bool")]
    enum NamedBool {
        #[serde(rename = "true")]
        Yes,
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(untagged)]
    enum Item {
        Map(NamedMap),
        Prefixed(Prefixed),
        Enum(NamedBool),
        Bool(bool),
    }

    let values = vec![
        Item::Map(NamedMap { ready: true }),
        Item::Prefixed(Prefixed { count: 7 }),
        Item::Enum(NamedBool::Yes),
        Item::Bool(true),
    ];
    let datum = export_json_instance(&values);
    for ty in ["rust$map", "rust$rust$map", "rust$bool", "bool"] {
        assert!(datum.atoms.iter().any(|a| a.r#type == ty));
    }
    full_roundtrip(values);
}

#[test]
fn enum_payloads_round_trip_through_a_buffering_visitor() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum E {
        E,
        EmptyTuple(),
        EmptyRecord {},
        Newtype(bool),
        Record { variant_value: bool },
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(untagged)]
    enum Buffered {
        Event(E),
    }

    for (value, kind, ordinal) in [
        (E::E, "unit_variant", 0),
        (E::EmptyTuple(), "tuple_variant", 1),
        (E::EmptyRecord {}, "struct_variant", 2),
        (E::Newtype(true), "newtype_variant", 3),
        (
            E::Record {
                variant_value: true,
            },
            "struct_variant",
            4,
        ),
    ] {
        let value = Buffered::Event(value);
        let datum = export_json_instance(&value);
        let relation = datum
            .relations
            .iter()
            .find(|r| r.id == "E.variant")
            .unwrap();
        let tuple = &relation.tuples[0];
        assert_eq!(tuple.types, ["E", "u32", kind]);
        let index = datum.atoms.iter().find(|a| a.id == tuple.atoms[1]).unwrap();
        assert_eq!(index.label, ordinal.to_string());
        full_roundtrip(value);
    }
}

#[test]
fn an_enum_requires_a_variant_relation() {
    #[derive(Deserialize)]
    enum Tag {
        V,
    }
    #[derive(Serialize)]
    struct V {}
    assert!(from_datum::<Tag>(&export_json_instance(&V {})).is_err());
}

#[test]
fn a_numeric_enum_reader_recovers_the_serde_ordinal() {
    use serde::de::{EnumAccess, VariantAccess, Visitor};
    use std::fmt;

    #[derive(Debug, PartialEq)]
    struct WireCode(u32);
    impl Serialize for WireCode {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_unit_variant("WireCode", self.0, "item")
        }
    }
    impl<'de> Deserialize<'de> for WireCode {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct CodeVisitor;
            impl<'de> Visitor<'de> for CodeVisitor {
                type Value = WireCode;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("an enum with a numeric variant identifier")
                }
                fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<WireCode, A::Error> {
                    let (code, variant) = data.variant::<u32>()?;
                    variant.unit_variant()?;
                    Ok(WireCode(code))
                }
            }
            d.deserialize_enum("WireCode", &[], CodeVisitor)
        }
    }
    full_roundtrip(vec![WireCode(7), WireCode(11), WireCode(7)]);
}

#[test]
fn a_numeric_atom_id_cannot_supply_a_missing_position() {
    let mut datum = export_json_instance(&vec![true]);
    let idx = datum
        .relations
        .iter_mut()
        .find(|r| r.name == "idx")
        .unwrap();
    idx.tuples[0].atoms[1] = "0".to_owned();
    assert!(from_datum::<Vec<bool>>(&datum).is_err());
}
