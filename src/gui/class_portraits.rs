use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;

macro_rules! portrait {
    ($slug:literal) => {
        (
            $slug,
            include_bytes!(concat!("../../assets/portraits/", $slug, "_male.png")) as &[u8],
        )
    };
}

// Le titre de fenêtre ne donne pas le sexe du personnage : on affiche le portrait masculin.
const PORTRAITS: [(&str, &[u8]); 19] = [
    portrait!("feca"),
    portrait!("osamodas"),
    portrait!("enutrof"),
    portrait!("sram"),
    portrait!("xelor"),
    portrait!("ecaflip"),
    portrait!("eniripsa"),
    portrait!("iop"),
    portrait!("cra"),
    portrait!("sadida"),
    portrait!("sacrieur"),
    portrait!("pandawa"),
    portrait!("roublard"),
    portrait!("zobal"),
    portrait!("steamer"),
    portrait!("eliotrope"),
    portrait!("huppermage"),
    portrait!("ouginak"),
    portrait!("forgelance"),
];

pub(super) struct ClassPortraits(HashMap<&'static str, TextureHandle>);

impl ClassPortraits {
    pub(super) fn load(ctx: &egui::Context) -> Self {
        Self(
            PORTRAITS
                .iter()
                .filter_map(|&(slug, bytes)| {
                    let image = decode(bytes).ok()?;
                    let texture =
                        ctx.load_texture(format!("portrait-{slug}"), image, TextureOptions::LINEAR);
                    Some((slug, texture))
                })
                .collect(),
        )
    }

    pub(super) fn for_class(&self, name: &str) -> Option<&TextureHandle> {
        self.0.get(slug_for_class(name)?)
    }
}

fn decode(bytes: &[u8]) -> image::ImageResult<ColorImage> {
    let rgba = image::load_from_memory(bytes)?.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn slug_for_class(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().as_str() {
        "féca" | "feca" => "feca",
        "osamodas" => "osamodas",
        "enutrof" => "enutrof",
        "sram" => "sram",
        "xélor" | "xelor" => "xelor",
        "ecaflip" | "écaflip" => "ecaflip",
        "eniripsa" | "éniripsa" => "eniripsa",
        "iop" => "iop",
        "crâ" | "cra" => "cra",
        "sadida" => "sadida",
        "sacrieur" | "sacrier" => "sacrieur",
        "pandawa" => "pandawa",
        "roublard" | "rogue" => "roublard",
        "zobal" | "masqueraider" => "zobal",
        "steamer" | "foggernaut" => "steamer",
        "eliotrope" | "éliotrope" => "eliotrope",
        "huppermage" => "huppermage",
        "ouginak" => "ouginak",
        "forgelance" => "forgelance",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_class_labels_without_guessing_an_unknown_class() {
        assert_eq!(slug_for_class(" FÉCA "), Some("feca"));
        assert_eq!(slug_for_class("Cra"), Some("cra"));
        assert_eq!(slug_for_class("Foggernaut"), slug_for_class("Steamer"));
        assert_eq!(slug_for_class("Classe inconnue"), None);
    }

    #[test]
    fn every_mapped_class_has_a_decodable_portrait() {
        for (slug, bytes) in PORTRAITS {
            let image = decode(bytes).unwrap_or_else(|error| panic!("{slug}: {error}"));
            assert!(image.width() > 0 && image.height() > 0, "{slug}");
        }
    }
}
