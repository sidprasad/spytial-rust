//! Properties of the atoms and relations that the Rust reader consumes.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Debug;

use proptest::prelude::*;
use proptest::test_runner::{FileFailurePersistence, RngAlgorithm, TestCaseResult, TestRng};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_value::Value;
use spytial::{export::try_export_json_instance, from_datum, jsondata::JsonDataInstance, replit};
use spytial_eval_corpus::pbt::{nest, Floats, Nest, Pool};

fn check_reconstruction<T>(value: &T, datum: &JsonDataInstance) -> TestCaseResult
where
    T: DeserializeOwned + PartialEq + Debug,
{
    let recovered: T = from_datum(datum)?;
    prop_assert_eq!(&recovered, value);
    prop_assert_eq!(replit::<T>(datum)?, format!("{value:?}"));
    Ok(())
}

// Atom identifiers carry identity only. Give them unrelated, numeric-looking
// names and reorder all three lists. Positions come from idx, not list order.
fn relabel_graph(datum: &mut JsonDataInstance, salt: u64) {
    let mut ids = HashMap::new();
    for (i, atom) in datum.atoms.iter_mut().enumerate() {
        let new = (salt ^ i as u64).to_string();
        ids.insert(std::mem::replace(&mut atom.id, new.clone()), new);
        if matches!(
            atom.r#type.as_str(),
            "Some"
                | "sequence"
                | "map"
                | "tuple"
                | "unit_variant"
                | "newtype_variant"
                | "tuple_variant"
                | "struct_variant"
        ) {
            atom.label = "arbitrary display text".to_owned();
        }
    }
    for relation in &mut datum.relations {
        for tuple in &mut relation.tuples {
            for id in &mut tuple.atoms {
                *id = ids[id].clone();
            }
        }
        relation.tuples.reverse();
    }
    datum.atoms.reverse();
    datum.relations.reverse();
}

fn shuffle<T>(items: &mut [T], rng: &mut TestRng) {
    for i in (1..items.len()).rev() {
        items.swap(i, rng.random_range(0..=i));
    }
}

fn shuffle_datum(datum: &mut JsonDataInstance, seed: &[u8; 32]) {
    let mut rng = TestRng::from_seed(RngAlgorithm::ChaCha, seed);
    shuffle(&mut datum.atoms, &mut rng);
    shuffle(&mut datum.relations, &mut rng);
    for relation in &mut datum.relations {
        shuffle(&mut relation.tuples, &mut rng);
    }
}

// Compare facts after applying the same ID correspondence to both exports.
// Nest serializes in a deterministic traversal order, including its BTreeMaps,
// so relabel_graph can pair atoms by occurrence even if their original IDs differ.
fn sorted_facts(datum: &mut JsonDataInstance) -> serde_json::Result<serde_json::Value> {
    datum.atoms.sort_by(|a, b| a.id.cmp(&b.id));
    datum.relations.sort_by(|a, b| a.id.cmp(&b.id));
    for relation in &mut datum.relations {
        relation
            .tuples
            .sort_by(|a, b| a.atoms.cmp(&b.atoms).then(a.types.cmp(&b.types)));
    }
    serde_json::to_value(datum)
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
enum Event {
    Event,
    EmptyTuple(),
    EmptyRecord {},
    Number(i16),
    Fields { variant_value: i16 },
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename = "map")]
struct NamedMap {
    flags: Vec<bool>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename = "rust$map")]
struct PrefixedMap {
    count: i16,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
enum Buffered {
    Event(Event),
    Map(NamedMap),
    Prefixed(PrefixedMap),
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "which", content = "data")]
enum TaggedWide {
    Signed(i128),
    Unsigned(u128),
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1024,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct("tests/relational_pbt.proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn every_generated_shape_survives_graph_relabeling(v in nest(Floats::Comparable, Pool::Wide), salt in any::<u64>()) {
        let mut datum = try_export_json_instance(&v)?;
        relabel_graph(&mut datum, salt);
        check_reconstruction(&v, &datum)?;
    }

    #[test]
    fn reexport_recovers_the_wire_datum(v in nest(Floats::WithNan, Pool::Wide),
        salt in any::<u64>(), seed in any::<[u8; 32]>()) {
        let mut input = try_export_json_instance(&v)?;
        relabel_graph(&mut input, salt);
        shuffle_datum(&mut input, &seed);
        let bytes = serde_json::to_vec(&input)?;
        let mut wire: JsonDataInstance = serde_json::from_slice(&bytes)?;
        let recovered: Nest = from_datum(&wire)?;
        let mut output = try_export_json_instance(&recovered)?;
        relabel_graph(&mut output, salt);
        prop_assert_eq!(sorted_facts(&mut wire)?, sorted_facts(&mut output)?);
    }

    #[test]
    fn compound_map_keys_survive_tuple_reordering(entries in prop::collection::btree_map(
        (any::<i16>(), prop::option::of(any::<String>())), any::<i128>(), 0..8),
        salt in any::<u64>(), seed in any::<[u8; 32]>()) {
        let mut datum = try_export_json_instance(&entries)?;
        relabel_graph(&mut datum, salt);
        shuffle_datum(&mut datum, &seed);
        check_reconstruction::<BTreeMap<_, _>>(&entries, &datum)?;
    }

    #[test]
    fn non_nan_floats_preserve_every_bit(b32 in any::<u32>(), b64 in any::<u64>()) {
        let f32s = [f32::from_bits(b32), -0.0, 0.0, f32::from_bits(1), f32::NEG_INFINITY];
        let f64s = [f64::from_bits(b64), -0.0, 0.0, f64::from_bits(1), f64::INFINITY];
        let datum = try_export_json_instance(&(f32s, f64s))?;
        let (got32, got64): ([f32; 5], [f64; 5]) = from_datum(&datum)?;
        for (want, got) in f32s.iter().zip(got32) {
            if want.is_nan() { prop_assert!(got.is_nan()); }
            else { prop_assert_eq!(want.to_bits(), got.to_bits()); }
        }
        for (want, got) in f64s.iter().zip(got64) {
            if want.is_nan() { prop_assert!(got.is_nan()); }
            else { prop_assert_eq!(want.to_bits(), got.to_bits()); }
        }
    }

    #[test]
    fn dynamic_readers_recover_widths_and_each_constructor(n in any::<i8>(), u in any::<u8>(),
        val in any::<bool>(), layers in prop::collection::vec(any::<bool>(), 0..12), salt in any::<u64>()) {
        // Every draw includes a bare Boolean and a Some(Boolean). Extra layers
        // interleave newtypes and options in arbitrary order around that leaf.
        let mut wrapped = Value::Bool(val);
        let mut some = 1;
        let mut newtypes = 0;
        for is_option in layers {
            wrapped = if is_option {
                some += 1;
                Value::Option(Some(Box::new(wrapped)))
            } else {
                newtypes += 1;
                Value::Newtype(Box::new(wrapped))
            };
        }
        let f = f32::from(n) / 7.0;
        let value = Value::Seq(vec![
            Value::Bool(val), Value::Option(Some(Box::new(Value::Bool(val)))), wrapped,
            Value::I8(n), Value::I16(n.into()), Value::I32(n.into()), Value::I64(n.into()),
            Value::U8(u), Value::U16(u.into()), Value::U32(u.into()), Value::U64(u.into()),
            Value::F32(f), Value::F64(f.into()),
        ]);
        let mut datum = try_export_json_instance(&value)?;
        for (kind, count) in [("Some", some), ("newtype_struct", newtypes)] {
            let wrappers: HashSet<_> = datum.atoms.iter().filter(|a| a.r#type == kind).map(|a| &a.id).collect();
            prop_assert_eq!(wrappers.len(), count);
            let edges: Vec<_> = datum.relations.iter().filter(|r| r.name == "value")
                .flat_map(|r| &r.tuples).filter(|t| wrappers.contains(&t.atoms[0])).collect();
            prop_assert_eq!(edges.len(), count);
            prop_assert_eq!(edges.iter().map(|t| &t.atoms[0]).collect::<HashSet<_>>(), wrappers);
        }
        relabel_graph(&mut datum, salt);
        check_reconstruction(&value, &datum)?;
    }

    #[test]
    fn buffered_enums_recover_empty_and_shadowing_payloads(n in any::<i16>(),
        flags in prop::collection::vec(any::<bool>(), 0..12), salt in any::<u64>()) {
        use Buffered::Event as Entry;
        let values = vec![Entry(Event::Event), Entry(Event::EmptyTuple()), Entry(Event::EmptyRecord {}),
            Entry(Event::Number(n)), Entry(Event::Fields { variant_value: n }), Buffered::Map(NamedMap { flags }),
            Buffered::Prefixed(PrefixedMap { count: n })];
        let mut datum = try_export_json_instance(&values)?;
        let expected = [
            ("Event", "unit_variant"), ("EmptyTuple", "tuple_variant"),
            ("EmptyRecord", "struct_variant"), ("Number", "newtype_variant"),
            ("Fields", "struct_variant"),
        ];
        let variants = datum.relations.iter().find(|r| r.id == "Event.variant").unwrap();
        let atoms: HashMap<_, _> = datum.atoms.iter().map(|a| (&a.id, a)).collect();
        prop_assert_eq!(variants.tuples.len(), expected.len());
        for (i, (name, kind)) in expected.iter().enumerate() {
            let tuple = variants.tuples.iter().find(|t| atoms[&t.atoms[0]].label == *name).unwrap();
            let ordinal = atoms[&tuple.atoms[1]];
            prop_assert_eq!(&ordinal.r#type, "u32");
            prop_assert_eq!(&ordinal.label, &i.to_string());
            prop_assert_eq!(&atoms[&tuple.atoms[2]].r#type, *kind);
        }
        for name in ["rust$map", "rust$rust$map"] {
            prop_assert!(datum.atoms.iter().any(|a| a.r#type == name));
        }
        relabel_graph(&mut datum, salt);
        check_reconstruction(&values, &datum)?;
    }

    #[test]
    fn adjacent_tags_decode_wide_integers_in_either_relation_order(
        i in any::<i128>(), u in any::<u128>(), salt in any::<u64>(),
    ) {
        let values = [TaggedWide::Signed(i), TaggedWide::Unsigned(u),
                      TaggedWide::Signed(i128::MIN), TaggedWide::Unsigned(u128::MAX)];
        let mut datum = try_export_json_instance(&values)?;
        check_reconstruction(&values, &datum)?;
        relabel_graph(&mut datum, salt);
        check_reconstruction(&values, &datum)?;
    }

    #[test]
    fn a_dangling_numeric_id_cannot_stand_in_for_an_index(values in prop::collection::vec(any::<bool>(), 1..12),
        pos in any::<u64>()) {
        let mut datum = try_export_json_instance(&values)?;
        let idx = datum.relations.iter_mut().find(|r| r.name == "idx").unwrap();
        idx.tuples[0].atoms[1] = pos.to_string();
        prop_assert!(from_datum::<Vec<bool>>(&datum).is_err());
    }

    #[test]
    fn nan_visits_have_distinct_ids(bits32 in any::<u32>(), bits64 in any::<u64>()) {
        // Include repeated occurrences of each exact bit pattern, both signs,
        // and nonzero mantissas. The visible scalar value is NaN in all cases.
        let a = f32::from_bits(bits32 | 0x7f80_0001);
        let b = f64::from_bits(bits64 | 0x7ff0_0000_0000_0001);
        let value = ([a, a, -a], [b, b, -b]);
        let datum = try_export_json_instance(&value)?;
        for kind in ["f32", "f64"] {
            let floats: Vec<_> = datum.atoms.iter().filter(|a| a.r#type == kind).collect();
            prop_assert_eq!(floats.len(), 3);
            prop_assert!(floats.iter().all(|a| a.label == "NaN"));
            let ids: HashSet<_> = floats.iter().map(|a| &a.id).collect();
            prop_assert_eq!(ids.len(), 3);
            let targets: Vec<_> = datum.relations.iter().filter(|r| r.name == "idx").flat_map(|r| &r.tuples)
                .map(|t| &t.atoms[2]).filter(|id| ids.contains(id)).collect();
            prop_assert_eq!(targets.len(), 3);
            prop_assert_eq!(targets.into_iter().collect::<HashSet<_>>(), ids);
        }
        let back: ([f32; 3], [f64; 3]) = from_datum(&datum)?;
        prop_assert!(back.0.iter().all(|x| x.is_nan()) && back.1.iter().all(|x| x.is_nan()));
        prop_assert_eq!(replit::<([f32; 3], [f64; 3])>(&datum)?, format!("{value:?}"));
    }
}
