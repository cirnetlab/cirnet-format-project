//! Generate structural schemas from the same fields that Serde reads and writes.

use super::{Id, Properties};
use crate::Digest;
use serde_json::{Number, Value, json};

pub(super) trait Wire {
    fn schema() -> Value;
}

macro_rules! record {
    ($(#[$doc:meta])* $name:ident {
        $($required:ident: $ty:ty),* $(,)?
        ; $($optional:ident: $option:ty),* $(,)?
    }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(pub $required: $ty,)*
            $(#[serde(default, skip_serializing_if = "Option::is_none")]
            pub $optional: Option<$option>,)*
        }

        impl $crate::engineering::wire::Wire for $name {
            fn schema() -> serde_json::Value {
                let mut properties = serde_json::Map::new();
                $(properties.insert(
                    stringify!($required).into(),
                    <$ty as $crate::engineering::wire::Wire>::schema(),
                );)*
                $(properties.insert(
                    stringify!($optional).into(),
                    serde_json::json!({
                        "anyOf": [<$option as $crate::engineering::wire::Wire>::schema(), {"type":"null"}]
                    }),
                );)*
                serde_json::json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": [$(stringify!($required)),*],
                    "properties": properties
                })
            }
        }
    };
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $value:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $(#[serde(rename = $value)] $variant),+
        }

        impl $crate::engineering::wire::Wire for $name {
            fn schema() -> serde_json::Value {
                serde_json::json!({"enum": [$($value),+]})
            }
        }
    };
}

pub(super) use {choices, record};

impl<T: Wire> Wire for Vec<T> {
    fn schema() -> Value {
        json!({"type":"array","items":T::schema()})
    }
}

impl<T: Wire, const N: usize> Wire for [T; N] {
    fn schema() -> Value {
        json!({"type":"array","items":T::schema(),"minItems":N,"maxItems":N})
    }
}

impl Wire for Id {
    fn schema() -> Value {
        json!({"type":"string","pattern":"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$"})
    }
}

impl Wire for Properties {
    fn schema() -> Value {
        json!({"type":"object","propertyNames":{
            "maxLength":128,
            "pattern":"^[A-Za-z0-9][A-Za-z0-9_-]*(\\.[A-Za-z0-9][A-Za-z0-9_-]*)+$"
        }})
    }
}

impl Wire for Digest {
    fn schema() -> Value {
        json!({"type":"string","pattern":"^[a-f0-9]{64}$"})
    }
}

impl Wire for String {
    fn schema() -> Value {
        json!({"type":"string"})
    }
}

impl Wire for i64 {
    fn schema() -> Value {
        json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX})
    }
}

impl Wire for u32 {
    fn schema() -> Value {
        json!({"type":"integer","minimum":0,"maximum":u32::MAX})
    }
}

impl Wire for f64 {
    fn schema() -> Value {
        json!({"type":"number"})
    }
}

impl Wire for Number {
    fn schema() -> Value {
        json!({"type":"number"})
    }
}

impl Wire for bool {
    fn schema() -> Value {
        json!({"type":"boolean"})
    }
}
