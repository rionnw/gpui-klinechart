//! Bounded two-generation shaped-text cache and GPUI line shaping helpers.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use gpui_kit::{
    FontFeatures, FontWeight, Hsla, ShapedLine, SharedString, TextRun, Window, font, px,
};

use crate::primitive::TextShaper;

static TABULAR_NUMS_FEATURES: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));

type TextShapeTuple<'a> = (&'a str, u32, [u32; 4], u32, &'a str, bool);

trait TextShapeLookup {
    fn as_tuple(&self) -> TextShapeTuple<'_>;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextShapeKey {
    text: String,
    font_size_bits: u32,
    color_bits: [u32; 4],
    weight_bits: u32,
    font_family: String,
    tabular_nums: bool,
}

impl TextShapeLookup for TextShapeKey {
    fn as_tuple(&self) -> TextShapeTuple<'_> {
        (
            self.text.as_str(),
            self.font_size_bits,
            self.color_bits,
            self.weight_bits,
            self.font_family.as_str(),
            self.tabular_nums,
        )
    }
}

struct TextShapeQuery<'a> {
    text: &'a str,
    font_size_bits: u32,
    color_bits: [u32; 4],
    weight_bits: u32,
    font_family: &'a str,
    tabular_nums: bool,
}

impl TextShapeLookup for TextShapeQuery<'_> {
    fn as_tuple(&self) -> TextShapeTuple<'_> {
        (
            self.text,
            self.font_size_bits,
            self.color_bits,
            self.weight_bits,
            self.font_family,
            self.tabular_nums,
        )
    }
}

impl<'a> Borrow<dyn TextShapeLookup + 'a> for TextShapeKey {
    fn borrow(&self) -> &(dyn TextShapeLookup + 'a) {
        self
    }
}

impl PartialEq for dyn TextShapeLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_tuple() == other.as_tuple()
    }
}

impl Eq for dyn TextShapeLookup + '_ {}

impl Hash for dyn TextShapeLookup + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_tuple().hash(state);
    }
}

const TEXT_CACHE_GENERATION_CAP: usize = 512;

/// Bounded two-generation shaped-text cache keyed by label text, font
/// attributes, and color.
///
/// Uses a borrowed trait-object lookup key so cache hits perform zero `String`
/// heap allocations, and promotes hits from `previous` into `current` so hot
/// entries stay resident instead of suffering periodic full-cache clears.
#[derive(Default)]
pub(crate) struct TextShapeCache {
    current: HashMap<TextShapeKey, ShapedLine>,
    previous: HashMap<TextShapeKey, ShapedLine>,
    #[cfg(test)]
    hits: usize,
    #[cfg(test)]
    misses: usize,
}

impl TextShapeCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.current.clear();
        self.previous.clear();
        #[cfg(test)]
        {
            self.hits = 0;
            self.misses = 0;
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }

    #[cfg(test)]
    pub(crate) fn hits(&self) -> usize {
        self.hits
    }

    #[cfg(test)]
    pub(crate) fn misses(&self) -> usize {
        self.misses
    }

    #[cfg(test)]
    pub(crate) fn contains_in_current(
        &self,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> bool {
        let query = TextShapeQuery {
            text,
            font_size_bits: font_size.to_bits(),
            color_bits: [
                color.h.to_bits(),
                color.s.to_bits(),
                color.l.to_bits(),
                color.a.to_bits(),
            ],
            weight_bits: weight.0.to_bits(),
            font_family,
            tabular_nums,
        };
        self.current.contains_key(&query as &dyn TextShapeLookup)
    }

    fn insert_current(&mut self, key: TextShapeKey, line: ShapedLine) {
        if self.current.len() >= TEXT_CACHE_GENERATION_CAP {
            self.previous.clear();
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        self.current.insert(key, line);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape(
        &mut self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> ShapedLine {
        let font_size_bits = font_size.to_bits();
        let color_bits = [
            color.h.to_bits(),
            color.s.to_bits(),
            color.l.to_bits(),
            color.a.to_bits(),
        ];
        let weight_bits = weight.0.to_bits();
        let query = TextShapeQuery {
            text,
            font_size_bits,
            color_bits,
            weight_bits,
            font_family,
            tabular_nums,
        };
        if let Some(line) = self.current.get(&query as &dyn TextShapeLookup) {
            #[cfg(test)]
            {
                self.hits += 1;
            }
            return line.clone();
        }
        if let Some((key, line)) = self.previous.remove_entry(&query as &dyn TextShapeLookup) {
            #[cfg(test)]
            {
                self.hits += 1;
            }
            self.insert_current(key, line.clone());
            return line;
        }
        #[cfg(test)]
        {
            self.misses += 1;
        }
        let line = shape_line_uncached(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        );
        self.insert_current(
            TextShapeKey {
                text: text.to_owned(),
                font_size_bits,
                color_bits,
                weight_bits,
                font_family: font_family.to_owned(),
                tabular_nums,
            },
            line.clone(),
        );
        line
    }
}

impl TextShaper for RefCell<TextShapeCache> {
    fn shape_text(
        &self,
        window: &mut Window,
        text: &str,
        font_size: f32,
        color: Hsla,
        weight: FontWeight,
        font_family: &str,
        tabular_nums: bool,
    ) -> ShapedLine {
        self.borrow_mut().shape(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        )
    }
}

pub(crate) fn shape_line_uncached(
    window: &mut Window,
    text: &str,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
    tabular_nums: bool,
) -> ShapedLine {
    let label: SharedString = text.to_owned().into();
    let mut font = font(font_family);
    font.weight = weight;
    if tabular_nums {
        font.features = TABULAR_NUMS_FEATURES.clone();
    }
    let run = TextRun {
        len: label.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(label, px(font_size), &[run], None)
}

#[cfg(test)]
mod tests {
    use std::borrow::Borrow;
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hash, Hasher};

    use super::{TextShapeKey, TextShapeLookup, TextShapeQuery};

    fn hash_lookup(k: &dyn TextShapeLookup) -> u64 {
        let mut h = DefaultHasher::new();
        k.hash(&mut h);
        h.finish()
    }

    #[test]
    fn text_shape_borrowed_lookup_matches_owned_key() {
        let owned = TextShapeKey {
            text: "100.50".to_owned(),
            font_size_bits: 12.0_f32.to_bits(),
            color_bits: [1, 2, 3, 4],
            weight_bits: 400.0_f32.to_bits(),
            font_family: ".SystemUIFont".to_owned(),
            tabular_nums: true,
        };
        let query = TextShapeQuery {
            text: "100.50",
            font_size_bits: 12.0_f32.to_bits(),
            color_bits: [1, 2, 3, 4],
            weight_bits: 400.0_f32.to_bits(),
            font_family: ".SystemUIFont",
            tabular_nums: true,
        };
        let owned_ref: &dyn TextShapeLookup = owned.borrow();
        let query_ref: &dyn TextShapeLookup = &query;
        assert!(owned_ref == query_ref);
        assert_eq!(hash_lookup(owned_ref), hash_lookup(query_ref));

        let non_tabular_query = TextShapeQuery {
            tabular_nums: false,
            ..query
        };
        let non_tabular_ref: &dyn TextShapeLookup = &non_tabular_query;
        assert!(owned_ref != non_tabular_ref);

        let mut map = HashMap::new();
        map.insert(owned, 42usize);
        assert_eq!(map.get(query_ref), Some(&42));
        assert_eq!(map.get(non_tabular_ref), None);
    }
}
