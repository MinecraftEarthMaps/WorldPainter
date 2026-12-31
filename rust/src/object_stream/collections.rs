// SPDX-License-Identifier: GPL-3.0-or-later
//! Java collection payloads used by project settings, materials and embedded JNBT.
use super::{Handle, Node, Result, Stream};

impl Stream {
    // Collections wrappers serialize their backing store as a field. The
    // elements belong to that store's writeObject annotations, not the wrapper.
    pub(crate) fn collection_store(&self, mut h: Handle) -> Result<Handle> {
        for _ in 0..32 {
            let field = match self.class_name(h) {
                Some("java.util.Arrays$ArrayList") => "a",
                Some(
                    "java.util.EnumSet$SerializationProxy"
                    | "com.google.common.collect.ImmutableSet$SerializedForm"
                    | "com.google.common.collect.ImmutableSortedSet$SerializedForm"
                    | "com.google.common.collect.ImmutableList$SerializedForm",
                ) => "elements",
                Some(name) if !name.starts_with("java.util.Collections$") => return Ok(h),
                None => return Ok(h),
                _ if self.instance_of(h, "java.util.Collections$UnmodifiableMap")
                    || self.instance_of(h, "java.util.Collections$SynchronizedMap")
                    || self.instance_of(h, "java.util.Collections$CheckedMap") =>
                {
                    "m"
                }
                _ if self.instance_of(h, "java.util.Collections$UnmodifiableCollection")
                    || self.instance_of(h, "java.util.Collections$SynchronizedCollection")
                    || self.instance_of(h, "java.util.Collections$CheckedCollection") =>
                {
                    "c"
                }
                _ => return Ok(h),
            };
            h = self.reference(h, field);
            if h == Handle::default() {
                return Err(format!("missing serialized collection field {field}").into());
            }
        }
        Err("cyclic or excessively nested collection wrapper".into())
    }

    pub fn list(&self, h: Handle) -> Result<Vec<Handle>> {
        let h = self.collection_store(h)?;
        if self.class_name(h) == Some("java.util.Collections$SingletonList") {
            return Ok(vec![self.reference(h, "element")]);
        }
        // Vector and Stack persist an array with spare capacity.
        if self.instance_of(h, "java.util.Vector") {
            let count = usize::try_from(
                self.number(h, "elementCount")
                    .ok_or("missing Vector size")?,
            )?;
            let Node::Objects(data, _) = self.node(self.reference(h, "elementData")) else {
                return Err("missing Vector data".into());
            };
            return Ok(data.get(..count).ok_or("invalid Vector size")?.to_vec());
        }
        Ok(self.elements(h).collect())
    }

    pub(crate) fn set_elements(&self, h: Handle) -> Result<Vec<Handle>> {
        let h = self.collection_store(h)?;
        match self.class_name(h) {
            Some("java.util.Collections$SingletonSet") => Ok(vec![self.reference(h, "element")]),
            // TreeSet writes the comparator before the elements, including a null comparator.
            Some("java.util.TreeSet") => Ok(self.elements(h).skip(1).collect()),
            Some("java.util.Collections$EmptySet") => Ok(vec![]),
            Some("java.util.HashSet" | "java.util.LinkedHashSet" | "java.util.CollSer") => {
                Ok(self.elements(h).collect())
            }
            None if h == Handle::default() || matches!(self.node(h), Node::Objects(_, _)) => {
                Ok(self.elements(h).collect())
            }
            other => Err(format!("unsupported serialized set {other:?}").into()),
        }
    }

    pub fn entries(&self, h: Handle) -> Result<Vec<(Handle, Handle)>> {
        let h = self.collection_store(h)?;
        if self.class_name(h) == Some("java.util.Collections$SingletonMap") {
            return Ok(vec![(self.reference(h, "k"), self.reference(h, "v"))]);
        }
        // Guava ImmutableMap.SerializedForm uses parallel arrays or an
        // immutable key set and value list. Preserve their shared iteration order.
        let keys = self.reference(h, "keys");
        let values = self.reference(h, "values");
        if self.instance_of(h, "com.google.common.collect.ImmutableMap$SerializedForm")
            || matches!(
                (self.node(keys), self.node(values)),
                (Node::Objects(_, _), Node::Objects(_, _))
            )
        {
            if keys == Handle::default() || values == Handle::default() {
                return Err("missing serialized map keys or values".into());
            }
            let keys = self.set_elements(keys)?;
            let values = self.list(values)?;
            if keys.len() != values.len() {
                return Err("unequal serialized map arrays".into());
            }
            return Ok(keys.into_iter().zip(values).collect());
        }
        let mut items = self.elements(h).collect::<Vec<_>>();
        // ConcurrentHashMap.writeObject terminates the pairs with two nulls.
        if self.instance_of(h, "java.util.concurrent.ConcurrentHashMap")
            && items.ends_with(&[Handle::default(); 2])
        {
            items.truncate(items.len() - 2);
        }
        if items.len() % 2 != 0 {
            return Err("incomplete map entry".into());
        }
        Ok(items
            .chunks_exact(2)
            .map(|pair| (pair[0], pair[1]))
            .collect())
    }
}
