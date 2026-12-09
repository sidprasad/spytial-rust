use spytial::jsondata::JsonDataInstance;
use std::collections::HashMap;

// Atom identifiers carry identity only. Give them unrelated, numeric-looking
// names and reorder all three lists. Positions come from idx, not list order.
pub fn relabel_graph(datum: &mut JsonDataInstance, salt: u64) {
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
