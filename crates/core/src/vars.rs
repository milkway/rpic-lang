//! The table of pic variables of one scope.
//!
//! A block `[ … ]` starts with every variable of the scope it is written
//! in, and what it assigns stays its own. Copying the whole table for each
//! block made a picture of ten thousand blocks and as many variables
//! quadratic (`CrullerDPV.m4` of Circuit_macros). So the table is layered:
//! what a scope has written since its last block sits in `top`; the rest is
//! a chain of frozen layers it shares with the blocks made from it. Each
//! frozen layer is more than twice the size of the one above it, so a
//! lookup walks O(log n) layers and freezing costs O(1) amortised per
//! assignment.

use std::collections::HashMap;
use std::sync::Arc;

/// `None` marks a name removed in this layer that a deeper one still has.
type Map = HashMap<String, Option<f64>>;

#[derive(Debug)]
pub struct Layer {
    map: Map,
    below: Option<Arc<Layer>>,
}

/// A frozen view of a table: what a block inherits.
pub type Frozen = Option<Arc<Layer>>;

fn layer_get(mut layer: Option<&Arc<Layer>>, name: &str) -> Option<f64> {
    while let Some(l) = layer {
        if let Some(v) = l.map.get(name) {
            return *v;
        }
        layer = l.below.as_ref();
    }
    None
}

/// Whether the frozen view has the variable.
pub fn frozen_has(frozen: &Frozen, name: &str) -> bool {
    layer_get(frozen.as_ref(), name).is_some()
}

#[derive(Debug, Default, Clone)]
pub struct Vars {
    top: Map,
    base: Frozen,
}

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        match self.top.get(name) {
            Some(v) => *v,
            None => layer_get(self.base.as_ref(), name),
        }
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn insert(&mut self, name: String, value: f64) {
        self.top.insert(name, Some(value));
    }

    pub fn remove(&mut self, name: &str) -> Option<f64> {
        let old = self.get(name);
        if layer_get(self.base.as_ref(), name).is_some() {
            self.top.insert(name.to_string(), None);
        } else {
            self.top.remove(name);
        }
        old
    }

    pub fn clear(&mut self) {
        self.top.clear();
        self.base = None;
    }

    /// Every variable, as one map (O(n): for the rare whole-table reads).
    pub fn to_map(&self) -> HashMap<String, f64> {
        let mut layers = Vec::new();
        let mut l = self.base.as_ref();
        while let Some(layer) = l {
            layers.push(&layer.map);
            l = layer.below.as_ref();
        }
        let mut out = HashMap::new();
        for map in layers.into_iter().rev().chain(std::iter::once(&self.top)) {
            for (k, v) in map {
                match v {
                    Some(v) => out.insert(k.clone(), *v),
                    None => out.remove(k),
                };
            }
        }
        out
    }

    /// Whether any variable's name starts with `prefix`.
    pub fn any_key_starts_with(&self, prefix: &str) -> bool {
        self.to_map().keys().any(|k| k.starts_with(prefix))
    }

    /// Freeze what this scope holds and give the frozen view; the table
    /// goes on from it. Nothing is copied but what keeps the layers
    /// geometric.
    pub fn freeze(&mut self) -> Frozen {
        if self.top.is_empty() {
            return self.base.clone();
        }
        let mut map = std::mem::take(&mut self.top);
        let mut below = self.base.take();
        while let Some(layer) = &below
            && layer.map.len() <= 2 * map.len()
        {
            let mut merged = layer.map.clone();
            merged.extend(map);
            map = merged;
            below = layer.below.clone();
        }
        if below.is_none() {
            map.retain(|_, v| v.is_some());
        }
        self.base = Some(Arc::new(Layer { map, below }));
        self.base.clone()
    }

    /// A table that starts as the frozen view.
    pub fn from_frozen(frozen: &Frozen) -> Self {
        Self {
            top: Map::new(),
            base: frozen.clone(),
        }
    }
}

impl std::ops::Index<&str> for Vars {
    type Output = f64;
    fn index(&self, name: &str) -> &f64 {
        let mut hit = self.top.get(name);
        let mut l = self.base.as_ref();
        while hit.is_none() {
            let layer = l.unwrap_or_else(|| panic!("no variable `{name}`"));
            hit = layer.map.get(name);
            l = layer.below.as_ref();
        }
        hit.and_then(|v| v.as_ref())
            .unwrap_or_else(|| panic!("no variable `{name}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_keep_the_semantics_of_one_map() {
        let mut model: HashMap<String, f64> = HashMap::new();
        let mut v = Vars::new();
        let mut seed = 12345u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for step in 0..20_000 {
            let name = format!("v{}", next() % 300);
            match next() % 10 {
                0 => {
                    assert_eq!(v.remove(&name), model.remove(&name));
                }
                1 => {
                    let frozen = v.freeze();
                    let child = Vars::from_frozen(&frozen);
                    assert_eq!(child.to_map(), model);
                    assert_eq!(frozen_has(&frozen, &name), model.contains_key(&name));
                }
                _ => {
                    v.insert(name.clone(), step as f64);
                    model.insert(name.clone(), step as f64);
                }
            }
            assert_eq!(v.get(&name), model.get(&name).copied());
        }
        assert_eq!(v.to_map(), model);
        // the chain stays short
        let mut depth = 0;
        let mut l = v.base.as_ref();
        while let Some(layer) = l {
            depth += 1;
            l = layer.below.as_ref();
        }
        assert!(depth <= 12, "depth {depth}");
    }

    #[test]
    fn a_child_does_not_write_into_its_parent() {
        let mut parent = Vars::new();
        parent.insert("a".into(), 1.0);
        let frozen = parent.freeze();
        let mut child = Vars::from_frozen(&frozen);
        child.insert("a".into(), 2.0);
        child.insert("b".into(), 3.0);
        child.remove("a");
        assert_eq!(parent.get("a"), Some(1.0));
        assert_eq!(parent.get("b"), None);
        assert_eq!(child.get("a"), None);
        assert_eq!(parent["a"], 1.0);
    }
}
