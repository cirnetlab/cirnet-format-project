use crate::{Error, Extensions, Result, manifest};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt};

/// An ASCII identifier unique within the scope of its declaring record.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Id(String);

impl Id {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        Self::try_from(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Id {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        manifest::check_token(&value, "engineering identifier")?;
        Ok(Self(value))
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Namespaced optional JSON data, retained by the typed codec.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Extensions")]
pub struct Properties(Extensions);

impl Properties {
    pub fn new(values: Extensions) -> Result<Self> {
        Self::try_from(values)
    }

    pub fn values(&self) -> &Extensions {
        &self.0
    }
}

impl TryFrom<Extensions> for Properties {
    type Error = Error;

    fn try_from(values: Extensions) -> Result<Self> {
        manifest::check_extensions(&values)?;
        Ok(Self(values))
    }
}

pub(super) fn invalid(message: impl Into<String>) -> Error {
    Error::Validation(message.into())
}

pub(super) fn indexed<'a, K: std::hash::Hash + Eq, T>(
    records: &'a [T],
    key: impl Fn(&'a T) -> K,
    label: &str,
) -> Result<HashMap<K, &'a T>> {
    let mut values = HashMap::with_capacity(records.len());
    for item in records {
        if values.insert(key(item), item).is_some() {
            return Err(invalid(format!("duplicate {label}")));
        }
    }
    Ok(values)
}

/// Resolve parent links in linear time without recursion, returning parent-before-child order.
pub(super) fn hierarchy<T>(
    records: &[T],
    id: impl Fn(&T) -> &Id,
    parent: impl Fn(&T) -> Option<&Id>,
) -> Result<Vec<(usize, Option<usize>)>> {
    let mut ids = HashMap::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        if ids.insert(id(record), index).is_some() {
            return Err(invalid(format!("duplicate hierarchy node {}", id(record))));
        }
    }
    let mut children = vec![Vec::new(); records.len()];
    let mut order = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        if let Some(parent) = parent(record) {
            let target = ids
                .get(parent)
                .ok_or_else(|| invalid(format!("missing parent {parent}")))?;
            children[*target].push(index);
        } else {
            order.push((index, None));
        }
    }
    let mut next = 0;
    while let Some(&(index, _)) = order.get(next) {
        order.extend(children[index].iter().map(|child| (*child, Some(index))));
        next += 1;
    }
    if order.len() != records.len() {
        return Err(invalid("cyclic hierarchy"));
    }
    Ok(order)
}

pub(super) fn electrical(values: &[super::ElectricalValue]) -> Result<()> {
    indexed(values, |value| &value.id, "electrical parameter ID")?;
    if values
        .iter()
        .any(|value| value.tolerance_ppm.is_some_and(|ppm| ppm > 1_000_000))
    {
        return Err(invalid("electrical tolerance exceeds one million ppm"));
    }
    Ok(())
}
