//! Localized labels for generated events. User-authored and archive labels are
//! preserved verbatim; only the built-in vocabulary is translated.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Nl,
    Es,
    De,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Nl => "nl",
            Language::Es => "es",
            Language::De => "de",
        }
    }
}

struct Translation {
    en: &'static str,
    nl: &'static str,
    es: &'static str,
    de: &'static str,
}

/// Built-in vocabulary. Keep the English key stable: it is used for matching.
const TRANSLATIONS: &[Translation] = &[
    // Place categories / activities
    Translation {
        en: "Park visit",
        nl: "Parkbezoek",
        es: "Visita al parque",
        de: "Parkbesuch",
    },
    Translation {
        en: "Museum visit",
        nl: "Museumbezoek",
        es: "Visita al museo",
        de: "Museumsbesuch",
    },
    Translation {
        en: "Sightseeing",
        nl: "Bezienswaardigheden",
        es: "Turismo",
        de: "Besichtigung",
    },
    Translation {
        en: "Meal out",
        nl: "Uit eten",
        es: "Comer fuera",
        de: "Essen gehen",
    },
    Translation {
        en: "Coffee stop",
        nl: "Koffiestop",
        es: "Pausa de café",
        de: "Kaffeepause",
    },
    Translation {
        en: "Drinks out",
        nl: "Iets drinken",
        es: "Salir a tomar algo",
        de: "Etwas trinken gehen",
    },
    Translation {
        en: "Night out",
        nl: "Avondje uit",
        es: "Salir de noche",
        de: "Ausgehen",
    },
    Translation {
        en: "Shopping",
        nl: "Winkelen",
        es: "Compras",
        de: "Einkaufen",
    },
    Translation {
        en: "Beach day",
        nl: "Stranddag",
        es: "Día de playa",
        de: "Strandtag",
    },
    Translation {
        en: "Waterfront walk",
        nl: "Wandeling langs het water",
        es: "Paseo junto al agua",
        de: "Spaziergang am Wasser",
    },
    Translation {
        en: "Sports",
        nl: "Sport",
        es: "Deporte",
        de: "Sport",
    },
    Translation {
        en: "Hotel stay",
        nl: "Hotelverblijf",
        es: "Estancia en hotel",
        de: "Hotelaufenthalt",
    },
    Translation {
        en: "Travel day",
        nl: "Reisdag",
        es: "Día de viaje",
        de: "Reisetag",
    },
    Translation {
        en: "Walk",
        nl: "Wandeling",
        es: "Paseo",
        de: "Spaziergang",
    },
    Translation {
        en: "City walk",
        nl: "Stadswandeling",
        es: "Paseo por la ciudad",
        de: "Stadtspaziergang",
    },
    Translation {
        en: "Nature walk",
        nl: "Natuurwandeling",
        es: "Paseo por la naturaleza",
        de: "Naturspaziergang",
    },
    Translation {
        en: "Sunset walk",
        nl: "Zonsondergangswandeling",
        es: "Paseo al atardecer",
        de: "Sonnenuntergangsspaziergang",
    },
    Translation {
        en: "Indoor gathering",
        nl: "Binnenfeest",
        es: "Reunión en interior",
        de: "Treffen drinnen",
    },
    Translation {
        en: "Indoor session",
        nl: "Binnenactiviteit",
        es: "Actividad en interior",
        de: "Aktivität drinnen",
    },
    Translation {
        en: "Photo walk",
        nl: "Fotowandeling",
        es: "Paseo fotográfico",
        de: "Fotospaziergang",
    },
    Translation {
        en: "At home",
        nl: "Thuis",
        es: "En casa",
        de: "Zuhause",
    },
    Translation {
        en: "Frequent spot",
        nl: "Vaste plek",
        es: "Lugar habitual",
        de: "Häufiger Ort",
    },
    // Time buckets and media nouns
    Translation {
        en: "Morning",
        nl: "Ochtend",
        es: "Mañana",
        de: "Morgen",
    },
    Translation {
        en: "Daytime",
        nl: "Overdag",
        es: "Día",
        de: "Tagsüber",
    },
    Translation {
        en: "Evening",
        nl: "Avond",
        es: "Tarde",
        de: "Abend",
    },
    Translation {
        en: "Night",
        nl: "Nacht",
        es: "Noche",
        de: "Nacht",
    },
    Translation {
        en: "photos",
        nl: "foto's",
        es: "fotos",
        de: "Fotos",
    },
    Translation {
        en: "video",
        nl: "video",
        es: "vídeo",
        de: "Video",
    },
    Translation {
        en: "media",
        nl: "media",
        es: "medios",
        de: "Medien",
    },
    Translation {
        en: "in",
        nl: "in",
        es: "en",
        de: "in",
    },
    // Visual / semantic labels
    Translation {
        en: "Birthday party",
        nl: "Verjaardagsfeest",
        es: "Fiesta de cumpleaños",
        de: "Geburtstagsfeier",
    },
    Translation {
        en: "Celebration",
        nl: "Feest",
        es: "Celebración",
        de: "Feier",
    },
    Translation {
        en: "Wedding",
        nl: "Bruiloft",
        es: "Boda",
        de: "Hochzeit",
    },
    Translation {
        en: "Playground",
        nl: "Speeltuin",
        es: "Parque infantil",
        de: "Spielplatz",
    },
    Translation {
        en: "Baby",
        nl: "Baby",
        es: "Bebé",
        de: "Baby",
    },
    Translation {
        en: "Family",
        nl: "Familie",
        es: "Familia",
        de: "Familie",
    },
    Translation {
        en: "Kids",
        nl: "Kinderen",
        es: "Niños",
        de: "Kinder",
    },
    Translation {
        en: "Children",
        nl: "Kinderen",
        es: "Niños",
        de: "Kinder",
    },
    Translation {
        en: "Portrait",
        nl: "Portret",
        es: "Retrato",
        de: "Porträt",
    },
    Translation {
        en: "Selfie",
        nl: "Selfie",
        es: "Selfi",
        de: "Selfie",
    },
    Translation {
        en: "Group photo",
        nl: "Groepsfoto",
        es: "Foto de grupo",
        de: "Gruppenfoto",
    },
    Translation {
        en: "Roof work",
        nl: "Dakwerk",
        es: "Trabajo en el tejado",
        de: "Dacharbeiten",
    },
    Translation {
        en: "Renovation",
        nl: "Verbouwing",
        es: "Reforma",
        de: "Renovierung",
    },
    Translation {
        en: "Tools / DIY",
        nl: "Gereedschap / klussen",
        es: "Herramientas / bricolaje",
        de: "Werkzeug / Heimwerken",
    },
    Translation {
        en: "Documents",
        nl: "Documenten",
        es: "Documentos",
        de: "Dokumente",
    },
    Translation {
        en: "Paperwork",
        nl: "Papierwerk",
        es: "Papeleo",
        de: "Papierkram",
    },
    Translation {
        en: "Screenshot",
        nl: "Screenshot",
        es: "Captura de pantalla",
        de: "Screenshot",
    },
    Translation {
        en: "Computer",
        nl: "Computer",
        es: "Ordenador",
        de: "Computer",
    },
    Translation {
        en: "Coffee",
        nl: "Koffie",
        es: "Café",
        de: "Kaffee",
    },
    Translation {
        en: "Flowers",
        nl: "Bloemen",
        es: "Flores",
        de: "Blumen",
    },
    Translation {
        en: "Beach",
        nl: "Strand",
        es: "Playa",
        de: "Strand",
    },
    Translation {
        en: "Museum",
        nl: "Museum",
        es: "Museo",
        de: "Museum",
    },
    Translation {
        en: "Campfire",
        nl: "Kampvuur",
        es: "Hoguera",
        de: "Lagerfeuer",
    },
    Translation {
        en: "Sunset",
        nl: "Zonsondergang",
        es: "Atardecer",
        de: "Sonnenuntergang",
    },
    Translation {
        en: "Travel",
        nl: "Reizen",
        es: "Viajes",
        de: "Reisen",
    },
    Translation {
        en: "Pets",
        nl: "Huisdieren",
        es: "Mascotas",
        de: "Haustiere",
    },
    Translation {
        en: "Toys",
        nl: "Speelgoed",
        es: "Juguetes",
        de: "Spielzeug",
    },
    Translation {
        en: "Car",
        nl: "Auto",
        es: "Coche",
        de: "Auto",
    },
    Translation {
        en: "Cycling",
        nl: "Fietsen",
        es: "Ciclismo",
        de: "Radfahren",
    },
    Translation {
        en: "Swimming",
        nl: "Zwemmen",
        es: "Natación",
        de: "Schwimmen",
    },
    Translation {
        en: "Snow",
        nl: "Sneeuw",
        es: "Nieve",
        de: "Schnee",
    },
    Translation {
        en: "Music",
        nl: "Muziek",
        es: "Música",
        de: "Musik",
    },
    Translation {
        en: "Kitchen",
        nl: "Keuken",
        es: "Cocina",
        de: "Küche",
    },
    Translation {
        en: "Study",
        nl: "Studie",
        es: "Estudio",
        de: "Lernen",
    },
    Translation {
        en: "Garden",
        nl: "Tuin",
        es: "Jardín",
        de: "Garten",
    },
    Translation {
        en: "Living room",
        nl: "Woonkamer",
        es: "Salón",
        de: "Wohnzimmer",
    },
    Translation {
        en: "Bedroom",
        nl: "Slaapkamer",
        es: "Dormitorio",
        de: "Schlafzimmer",
    },
    Translation {
        en: "Bathroom",
        nl: "Badkamer",
        es: "Baño",
        de: "Badezimmer",
    },
    Translation {
        en: "Office",
        nl: "Kantoor",
        es: "Oficina",
        de: "Büro",
    },
    Translation {
        en: "Church",
        nl: "Kerk",
        es: "Iglesia",
        de: "Kirche",
    },
    Translation {
        en: "Castle",
        nl: "Kasteel",
        es: "Castillo",
        de: "Schloss",
    },
    Translation {
        en: "Festival",
        nl: "Festival",
        es: "Festival",
        de: "Festival",
    },
    Translation {
        en: "Christmas",
        nl: "Kerst",
        es: "Navidad",
        de: "Weihnachten",
    },
    Translation {
        en: "Halloween",
        nl: "Halloween",
        es: "Halloween",
        de: "Halloween",
    },
    Translation {
        en: "Fireworks",
        nl: "Vuurwerk",
        es: "Fuegos artificiales",
        de: "Feuerwerk",
    },
    Translation {
        en: "Mountains",
        nl: "Bergen",
        es: "Montañas",
        de: "Berge",
    },
    Translation {
        en: "Lake",
        nl: "Meer",
        es: "Lago",
        de: "See",
    },
    Translation {
        en: "Forest",
        nl: "Bos",
        es: "Bosque",
        de: "Wald",
    },
    Translation {
        en: "Food",
        nl: "Eten",
        es: "Comida",
        de: "Essen",
    },
    Translation {
        en: "Indoor",
        nl: "Binnen",
        es: "Interior",
        de: "Drinnen",
    },
    Translation {
        en: "Outdoor",
        nl: "Buiten",
        es: "Exterior",
        de: "Draußen",
    },
];

/// Translate a generated label phrase. Unknown phrases (including user and
/// archive folder labels) are returned unchanged.
pub fn localize(language: Language, english: &str) -> String {
    if language == Language::En {
        return english.to_string();
    }
    TRANSLATIONS
        .iter()
        .find(|entry| entry.en == english)
        .map(|entry| match language {
            Language::En => entry.en,
            Language::Nl => entry.nl,
            Language::Es => entry.es,
            Language::De => entry.de,
        })
        .unwrap_or(english)
        .to_string()
}

/// Turn a localized phrase into the lower-case form used after a comma, e.g.
/// `At home, family - Hilversum` / `Thuis, familie - Hilversum`. German nouns
/// stay capitalized.
pub fn qualifier(language: Language, label: &str) -> String {
    let localized = localize(language, label);
    if language == Language::De {
        return localized;
    }
    let mut chars = localized.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_lowercase(), chars.as_str()),
        None => localized,
    }
}

/// Natural phrase for a time bucket when a location follows, e.g.
/// `Por la mañana en Hilversum`.
pub fn time_phrase(language: Language, bucket: &str) -> String {
    match language {
        Language::En => bucket.to_string(),
        Language::Nl => localize(language, bucket),
        Language::Es => match bucket {
            "Morning" => "Por la mañana".to_string(),
            "Daytime" => "Durante el día".to_string(),
            "Evening" => "Por la tarde".to_string(),
            _ => "Por la noche".to_string(),
        },
        Language::De => match bucket {
            "Morning" => "Morgens".to_string(),
            "Daytime" => "Tagsüber".to_string(),
            "Evening" => "Abends".to_string(),
            _ => "Nachts".to_string(),
        },
    }
}

/// Natural phrase for a time bucket without a location, e.g. `Fotos am Morgen`.
pub fn time_media_label(language: Language, bucket: &str, media: &str) -> String {
    if language == Language::En {
        return format!("{bucket} {media}");
    }
    if language == Language::Nl {
        return format!(
            "{} {}",
            localize(language, bucket),
            localize(language, media)
        );
    }
    let media_es = match media {
        "photos" => "Fotos",
        "video" => "Vídeo",
        _ => "Contenido",
    };
    let media_de = match media {
        "photos" => "Fotos",
        "video" => "Video",
        _ => "Medien",
    };
    match language {
        Language::Es => match bucket {
            "Morning" => format!("{media_es} de la mañana"),
            "Daytime" => format!("{media_es} durante el día"),
            "Evening" => format!("{media_es} de la tarde"),
            _ => format!("{media_es} de la noche"),
        },
        Language::De => match bucket {
            "Morning" => format!("{media_de} am Morgen"),
            "Daytime" => format!("{media_de} tagsüber"),
            "Evening" => format!("{media_de} am Abend"),
            _ => format!("{media_de} in der Nacht"),
        },
        _ => format!("{bucket} {media}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_generated_labels() {
        assert_eq!(localize(Language::Nl, "Park visit"), "Parkbezoek");
        assert_eq!(localize(Language::Nl, "At home"), "Thuis");
        assert_eq!(localize(Language::Nl, "photos"), "foto's");
        assert_eq!(localize(Language::En, "Park visit"), "Park visit");
        assert_eq!(localize(Language::Es, "Park visit"), "Visita al parque");
        assert_eq!(localize(Language::De, "Park visit"), "Parkbesuch");
        assert_eq!(localize(Language::De, "Family"), "Familie");
    }

    #[test]
    fn leaves_unknown_labels_alone() {
        assert_eq!(
            localize(Language::Nl, "Mijn eigen label"),
            "Mijn eigen label"
        );
    }

    #[test]
    fn lowercases_qualifiers() {
        assert_eq!(qualifier(Language::Nl, "Family"), "familie");
        assert_eq!(qualifier(Language::En, "Family"), "family");
        assert_eq!(qualifier(Language::Es, "Family"), "familia");
        assert_eq!(qualifier(Language::De, "Family"), "Familie");
    }

    #[test]
    fn natural_time_labels() {
        assert_eq!(
            time_media_label(Language::Es, "Morning", "photos"),
            "Fotos de la mañana"
        );
        assert_eq!(
            time_media_label(Language::De, "Evening", "video"),
            "Video am Abend"
        );
        assert_eq!(time_phrase(Language::Es, "Morning"), "Por la mañana");
        assert_eq!(time_phrase(Language::De, "Night"), "Nachts");
    }
}
