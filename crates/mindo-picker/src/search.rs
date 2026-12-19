//! Search by file name.

use std::path::PathBuf;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// The images with their names ready to be searched.
#[derive(Default)]
pub struct Catalogue {
    images: Vec<PathBuf>,
    keys: Vec<String>,
}

impl Catalogue {
    pub fn new(images: Vec<PathBuf>) -> Self {
        let name = |image: &PathBuf| image.file_stem().map(|name| name.to_string_lossy().into());
        let keys = images.iter().map(|image| fold(&name(image).unwrap_or(String::new()))).collect();
        Self { images, keys }
    }

    pub fn images(&self) -> &[PathBuf] {
        &self.images
    }

    /// The positions of the images whose name has every word of the text, in
    /// any order. Neither case nor accents matter.
    pub fn search(&self, text: &str) -> Vec<usize> {
        let text = fold(text);
        let words: Vec<_> = text.split_whitespace().collect();
        let matches = |key: &String| words.iter().all(|word| key.contains(word));
        (0..self.keys.len()).filter(|&i| matches(&self.keys[i])).collect()
    }
}

fn fold(text: &str) -> String {
    text.nfd().filter(|&c| !is_combining_mark(c)).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Catalogue {
        let names = ["Río Verde.jpg", "a/mountain_LAKE-01.png", "b/lake.house.jpg", "jpg/x.jpg"];
        Catalogue::new(names.map(PathBuf::from).to_vec())
    }

    #[test]
    fn an_empty_search_gives_everything_in_order() {
        assert_eq!(catalogue().search("  "), [0, 1, 2, 3]);
    }

    #[test]
    fn words_match_in_any_order_without_case_or_accents() {
        let catalogue = catalogue();
        assert_eq!(catalogue.search("lake"), [1, 2]);
        assert_eq!(catalogue.search("Lake MOUNT"), [1]);
        assert_eq!(catalogue.search("rio"), [0]);
        // The accent as a separate character, as some systems write it.
        assert_eq!(catalogue.search("ri\u{301}o"), [0]);
        assert!(catalogue.search("lake river").is_empty());
    }

    #[test]
    fn neither_folders_nor_extensions_count() {
        assert!(catalogue().search("jpg").is_empty());
        assert_eq!(catalogue().search("lake.house"), [2]);
    }
}
