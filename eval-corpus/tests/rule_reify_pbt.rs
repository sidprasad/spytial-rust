//! One independently specified datum and round-trip property per Serde callback.
mod support;

use std::collections::BTreeSet;
use std::fmt::{Debug, Display};

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use spytial::{export::try_export_json_instance, from_datum, jsondata::JsonDataInstance, replit};
use spytial_eval_corpus::{Empty, Pair, Point, UnitStruct, SERDE_DATA_MODEL};

// A rule names the atoms it expects and uses their opaque IDs to spell out
// exactly its tuples. Unmentioned atoms, extra tuples and duplicate tuples fail.
struct Rule<'a> {
    datum: &'a JsonDataInstance,
    atoms: BTreeSet<&'a str>,
    tuples: Vec<(&'static str, Vec<&'a str>)>,
}

impl<'a> Rule<'a> {
    fn atom(&mut self, kind: &str, label: Option<&str>) -> &'a str {
        let mut matches = self
            .datum
            .atoms
            .iter()
            .filter(|a| a.r#type == kind && label.map_or(true, |label| a.label == label));
        let atom = matches
            .next()
            .unwrap_or_else(|| panic!("missing {kind} atom with label {label:?}"));
        assert!(
            matches.next().is_none(),
            "multiple {kind} atoms with label {label:?}"
        );
        self.atoms.insert(&atom.id);
        &atom.id
    }

    fn named(&mut self, kind: &str, value: impl Display) -> &'a str {
        self.atom(kind, Some(&value.to_string()))
    }

    fn tuple<const N: usize>(&mut self, name: &'static str, atoms: [&'a str; N]) {
        self.tuples.push((name, Vec::from(atoms)));
    }

    fn index(&mut self, source: &'a str, i: usize, target: &'a str) {
        let position = self.named("u64", i);
        self.tuple("idx", [source, position, target]);
    }

    fn indices(&mut self, source: &'a str, values: &[i32]) {
        for (i, value) in values.iter().enumerate() {
            let target = self.named("i32", value);
            self.index(source, i, target);
        }
    }

    fn some(&mut self, child: &'a str) -> &'a str {
        // The child's incoming value edge identifies the wrapper even when
        // nested Some atoms have the same type and display label.
        let mut parents = self
            .datum
            .relations
            .iter()
            .filter(|rel| rel.name == "value")
            .flat_map(|rel| &rel.tuples)
            .filter_map(|tuple| match tuple.atoms.as_slice() {
                [source, target] if target == child => Some(source.as_str()),
                _ => None,
            });
        let wrapper = parents.next().expect("missing Some wrapper");
        assert!(
            parents.next().is_none(),
            "ambiguous wrapper in this option chain"
        );
        assert!(self
            .datum
            .atoms
            .iter()
            .any(|a| a.id == wrapper && a.r#type == "Some"));
        assert!(self.atoms.insert(wrapper), "expected a fresh Some");
        self.tuple("value", [wrapper, child]);
        wrapper
    }

    fn variant(&mut self, name: &str, ordinal: u32, kind: &str) -> (&'a str, &'a str) {
        let root = self.named("rust$map", name); // The test enum's Serde name is "map".
        let ordinal = self.named("u32", ordinal);
        let payload = self.atom(kind, None);
        self.tuple("variant", [root, ordinal, payload]);
        (root, payload)
    }

    fn verify(mut self) {
        assert_eq!(
            self.atoms.len(),
            self.datum.atoms.len(),
            "extra or duplicate atom"
        );
        let mut actual = Vec::new();
        for relation in &self.datum.relations {
            assert!(
                !relation.tuples.is_empty(),
                "unexpected empty relation {}",
                relation.name
            );
            for tuple in &relation.tuples {
                actual.push((
                    relation.name.as_str(),
                    tuple.atoms.iter().map(String::as_str).collect(),
                ));
            }
        }
        actual.sort_unstable();
        self.tuples.sort_unstable();
        assert_eq!(actual, self.tuples);
    }
}

// Use the same rule before reification and after re-export. This permits fresh
// IDs and compares only the declared meaning of labels. Most values also use
// Rust equality; floats supply a bit/NaN comparison in their own properties.
fn exercise<T: Serialize + DeserializeOwned + Debug>(
    value: &T,
    specify: impl Fn(&mut Rule<'_>),
) -> T {
    let verify = |d: &JsonDataInstance| {
        let mut rule = Rule {
            datum: d,
            atoms: BTreeSet::new(),
            tuples: Vec::new(),
        };
        specify(&mut rule);
        rule.verify();
    };
    let mut datum = try_export_json_instance(value).unwrap();
    verify(&datum);
    support::relabel_graph(&mut datum, 0xd1ce_f00d);
    let recovered = from_datum::<T>(&datum).unwrap();
    assert_eq!(replit::<T>(&datum).unwrap(), format!("{value:?}"));
    verify(&try_export_json_instance(&recovered).unwrap());
    recovered
}

fn check<T: Serialize + DeserializeOwned + Debug + PartialEq>(
    value: &T,
    specify: impl Fn(&mut Rule<'_>),
) {
    assert_eq!(&exercise(value, specify), value);
}

// Test the value at the root, then repeat it to check that every position
// refers to the same atom. The singleton rules vary the number of occurrences.
fn shared<T: Serialize + DeserializeOwned + Clone + Debug + PartialEq>(
    value: &T,
    count: usize,
    identify: impl for<'a> Fn(&mut Rule<'a>) -> &'a str,
) {
    check(value, |r| {
        identify(r);
    });
    check(&vec![value.clone(); count], |r| {
        let seq = r.atom("sequence", None);
        let item = identify(r);
        for i in 0..count {
            r.index(seq, i, item);
        }
    });
}

fn scalar<T: Serialize + DeserializeOwned + Clone + Debug + Display + PartialEq>(
    kind: &str,
    value: T,
) {
    shared(&value, 2, |r| r.named(kind, &value));
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "map")]
enum Example {
    Unit,
    Wrap(i32),
    Pair(i32, i32),
    Fields { x: i32, y: i32 },
    Tuple0(),
    Record0 {},
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Wrapped(i32);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Tuple0();

// Keep the property names and the coverage check in the same declaration.
// The independent category list is shared with the recursive corpus.
macro_rules! rule_properties {
    ($(fn $rule:ident($($args:tt)*) $body:block)*) => {
        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 1024,
                failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                    "tests/rule_reify_pbt.proptest-regressions",
                ))),
                ..ProptestConfig::default()
            })]
            $(#[test] fn $rule($($args)*) $body)*
        }

        #[test]
        fn every_serde_rule_has_a_property() {
            let mut expected = BTreeSet::new();
            for category in SERDE_DATA_MODEL {
                match category {
                    "option" => expected.extend(["serialize_some".to_owned(), "serialize_none".to_owned()]),
                    "byte array" => { expected.insert("serialize_bytes".to_owned()); }
                    "string" => { expected.insert("serialize_str".to_owned()); }
                    other => { expected.insert(format!("serialize_{other}")); }
                }
            }
            assert_eq!(BTreeSet::from([$(stringify!($rule).to_owned()),*]), expected);
        }
    };
}

rule_properties! {
    fn serialize_bool(v in any::<bool>()) { scalar("bool", v); }
    fn serialize_i8(v in any::<i8>()) { scalar("i8", v); }
    fn serialize_i16(v in any::<i16>()) { scalar("i16", v); }
    fn serialize_i32(v in any::<i32>()) { scalar("i32", v); }
    fn serialize_i64(v in any::<i64>()) { scalar("i64", v); }
    fn serialize_i128(v in any::<i128>()) { scalar("i128", v); }
    fn serialize_u8(v in any::<u8>()) { scalar("u8", v); }
    fn serialize_u16(v in any::<u16>()) { scalar("u16", v); }
    fn serialize_u32(v in any::<u32>()) { scalar("u32", v); }
    fn serialize_u64(v in any::<u64>()) { scalar("u64", v); }
    fn serialize_u128(v in any::<u128>()) { scalar("u128", v); }
    fn serialize_char(v in any::<char>()) { scalar("char", v); }
    fn serialize_str(v in any::<String>()) { scalar("string", v); }

    fn serialize_f32(bits in any::<u32>()) {
        for v in [f32::from_bits(bits), -0.0, f32::from_bits(bits | 0x7f80_0001)] {
            let back = exercise(&v, |r| { r.named("f32", v); });
            if v.is_nan() { prop_assert!(back.is_nan()); }
            else { prop_assert_eq!(back.to_bits(), v.to_bits()); }
        }
    }
    fn serialize_f64(bits in any::<u64>()) {
        for v in [f64::from_bits(bits), -0.0, f64::from_bits(bits | 0x7ff0_0000_0000_0001)] {
            let back = exercise(&v, |r| { r.named("f64", v); });
            if v.is_nan() { prop_assert!(back.is_nan()); }
            else { prop_assert_eq!(back.to_bits(), v.to_bits()); }
        }
    }
    fn serialize_bytes(bytes in prop::collection::vec(any::<u8>(), 0..24)) {
        // Value::Bytes invokes serialize_bytes directly, with no newtype wrapper.
        let label = format!("{bytes:?}");
        shared(&serde_value::Value::Bytes(bytes), 2, |r| r.named("bytes", &label));
    }

    fn serialize_none(n in 1..12usize) {
        shared(&None::<i32>, n, |r| r.named("None", "None"));
    }
    fn serialize_some(child in any::<i32>()) {
        check(&Some(child), |r| {
            let leaf = r.named("i32", child);
            r.some(leaf);
        });
        check(&Some(None::<i32>), |r| {
            let leaf = r.named("None", "None");
            r.some(leaf);
        });
        check(&Some(Some(child)), |r| {
            let leaf = r.named("i32", child);
            let inner = r.some(leaf);
            r.some(inner);
        });
    }
    fn serialize_unit(n in 1..12usize) {
        shared(&(), n, |r| r.named("unit", "()"));
    }
    fn serialize_unit_struct(n in 1..12usize) {
        shared(&UnitStruct, n, |r| r.named("unit_struct", "UnitStruct"));
    }
    fn serialize_seq(values in prop::collection::vec(-4..=4i32, 0..12)) {
        check(&values, |r| { let seq = r.atom("sequence", None); r.indices(seq, &values); });
    }
    fn serialize_tuple(a in any::<i32>(), b in any::<i32>()) {
        check(&(a, b), |r| { let parent = r.atom("tuple", None); r.indices(parent, &[a, b]); });
        check(&[0i32; 0], |r| { r.atom("tuple", None); });
    }
    fn serialize_tuple_struct(a in any::<i32>(), b in any::<i32>()) {
        check(&Pair(a, b), |r| { let parent = r.named("tuple_struct", "Pair"); r.indices(parent, &[a, b]); });
        check(&Tuple0(), |r| { r.named("tuple_struct", "Tuple0"); });
    }
    fn serialize_map(entries in prop::collection::btree_map(-8..=8i16, -4..=4i32, 0..10)) {
        check(&entries, |r| {
            let map = r.atom("map", None);
            for (k, v) in &entries {
                let key = r.named("i16", k);
                let value = r.named("i32", v);
                r.tuple("map_entry", [map, key, value]);
            }
        });
    }
    fn serialize_struct(x in any::<i32>(), y in any::<i32>()) {
        check(&Point { x, y }, |r| {
            let parent = r.atom("Point", None);
            let x = r.named("i32", x);
            let y = r.named("i32", y);
            r.tuple("x", [parent, x]);
            r.tuple("y", [parent, y]);
        });
        check(&Empty {}, |r| { r.atom("Empty", None); });
    }
    fn serialize_newtype_struct(v in any::<i32>()) {
        check(&Wrapped(v), |r| {
            let wrapper = r.named("newtype_struct", "Wrapped");
            let child = r.named("i32", v);
            r.tuple("value", [wrapper, child]);
        });
    }
    fn serialize_unit_variant(n in 1..12usize) {
        shared(&Example::Unit, n, |r| r.variant("Unit", 0, "unit_variant").0);
    }
    fn serialize_newtype_variant(v in any::<i32>()) {
        check(&Example::Wrap(v), |r| {
            let (_, payload) = r.variant("Wrap", 1, "newtype_variant");
            let child = r.named("i32", v);
            r.tuple("variant_value", [payload, child]);
        });
    }
    fn serialize_tuple_variant(a in any::<i32>(), b in any::<i32>()) {
        check(&Example::Pair(a, b), |r| {
            let (_, payload) = r.variant("Pair", 2, "tuple_variant");
            r.indices(payload, &[a, b]);
        });
        check(&Example::Tuple0(), |r| { r.variant("Tuple0", 4, "tuple_variant"); });
    }
    fn serialize_struct_variant(x in any::<i32>(), y in any::<i32>()) {
        check(&Example::Fields { x, y }, |r| {
            let (_, payload) = r.variant("Fields", 3, "struct_variant");
            let x = r.named("i32", x);
            let y = r.named("i32", y);
            r.tuple("x", [payload, x]);
            r.tuple("y", [payload, y]);
        });
        check(&Example::Record0 {}, |r| { r.variant("Record0", 5, "struct_variant"); });
    }
}
