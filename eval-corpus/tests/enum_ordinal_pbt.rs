//! A variant has a serialized name and a u32 ordinal. Exercise integer readers
//! at the enum access entry point with ordinals independent of the name.
use std::{fmt, marker::PhantomData};

use proptest::prelude::*;
use serde::de::{EnumAccess, VariantAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use spytial::{export::try_export_json_instance, from_datum, replit};

struct WireTag(u32);

impl Serialize for WireTag {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_unit_variant("WireTag", self.0, "item")
    }
}

#[derive(Debug, PartialEq)]
struct Ordinal<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordinal<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ReadOrdinal<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ReadOrdinal<T> {
            type Value = Ordinal<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a unit variant")
            }

            fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                let (index, payload) = data.variant::<T>()?;
                payload.unit_variant()?;
                Ok(Ordinal(index))
            }
        }

        d.deserialize_enum("WireTag", &[], ReadOrdinal(PhantomData))
    }
}

proptest! {
    #[test]
    fn integer_readers_recover_the_ordinal(n in prop_oneof![any::<u32>(), 0..=256u32]) {
        let datum = try_export_json_instance(&WireTag(n))?;
        prop_assert_eq!(from_datum::<Ordinal<String>>(&datum)?.0, "item");
        prop_assert_eq!(from_datum::<Ordinal<u32>>(&datum)?.0, n);
        prop_assert_eq!(from_datum::<Ordinal<u64>>(&datum)?.0, u64::from(n));
        prop_assert_eq!(from_datum::<Ordinal<i64>>(&datum)?.0, i64::from(n));
        prop_assert_eq!(from_datum::<Ordinal<u128>>(&datum)?.0, u128::from(n));
        prop_assert_eq!(from_datum::<Ordinal<i128>>(&datum)?.0, i128::from(n));
        prop_assert_eq!(from_datum::<Ordinal<u8>>(&datum).ok().map(|o| o.0), u8::try_from(n).ok());
        prop_assert_eq!(from_datum::<Ordinal<i8>>(&datum).ok().map(|o| o.0), i8::try_from(n).ok());
        prop_assert_eq!(replit::<Ordinal<u64>>(&datum)?, format!("{:?}", Ordinal(u64::from(n))));
    }
}
