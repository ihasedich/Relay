use crate::models::{Provider, ProviderFilter, Relay};
use rand::Rng;
use std::collections::BTreeMap;

/// Approximate geographic (latitude, longitude) centroid for ISO-3166 alpha-2 country codes,
/// used to place relays without exact coordinates accurately on the world map.
pub fn country_centroid(code: &str) -> Option<(f64, f64)> {
    let upper = code.trim().to_ascii_uppercase();
    let coords = match upper.as_str() {
        "AD" => (42.5, 1.5),
        "AE" => (24.4, 54.4),
        "AL" => (41.3, 19.8),
        "AM" => (40.2, 44.5),
        "AO" => (-8.8, 13.2),
        "AR" => (-34.6, -58.4),
        "AT" => (48.2, 16.4),
        "AU" => (-33.9, 151.2),
        "AZ" => (40.4, 49.9),
        "BA" => (43.9, 18.4),
        "BD" => (23.8, 90.4),
        "BE" => (50.8, 4.4),
        "BG" => (42.7, 23.3),
        "BH" => (26.2, 50.6),
        "BO" => (-16.5, -68.1),
        "BR" => (-23.5, -46.6),
        "BS" => (25.0, -77.3),
        "BT" => (27.5, 89.6),
        "BY" => (53.9, 27.6),
        "CA" => (43.7, -79.4),
        "CH" => (47.4, 8.5),
        "CI" => (5.3, -4.0),
        "CL" => (-33.4, -70.6),
        "CN" => (31.2, 121.5),
        "CO" => (4.7, -74.1),
        "CR" => (9.9, -84.1),
        "CY" => (35.2, 33.4),
        "CZ" => (50.1, 14.4),
        "DE" => (52.5, 13.4),
        "DK" => (55.7, 12.6),
        "DO" => (18.5, -69.9),
        "DZ" => (36.8, 3.1),
        "EC" => (-0.2, -78.5),
        "EE" => (59.4, 24.7),
        "EG" => (30.0, 31.2),
        "ES" => (40.4, -3.7),
        "ET" => (9.0, 38.7),
        "FI" => (60.2, 24.9),
        "FR" => (48.9, 2.3),
        "GB" | "UK" => (51.5, -0.1),
        "GE" => (41.7, 44.8),
        "GH" => (5.6, -0.2),
        "GL" => (64.2, -51.7),
        "GR" => (38.0, 23.7),
        "GT" => (14.6, -90.5),
        "HK" => (22.3, 114.2),
        "HN" => (14.1, -87.2),
        "HR" => (45.8, 16.0),
        "HU" => (47.5, 19.0),
        "ID" => (-6.2, 106.8),
        "IE" => (53.3, -6.3),
        "IL" => (32.1, 34.8),
        "IM" => (54.2, -4.5),
        "IN" => (19.1, 72.9),
        "IQ" => (33.3, 44.4),
        "IS" => (64.1, -21.9),
        "IT" => (45.5, 9.2),
        "JM" => (18.0, -76.8),
        "JO" => (31.9, 35.9),
        "JP" => (35.7, 139.7),
        "KE" => (-1.3, 36.8),
        "KH" => (11.6, 104.9),
        "KR" => (37.6, 127.0),
        "KW" => (29.4, 48.0),
        "KZ" => (51.2, 71.4),
        "LA" => (18.0, 102.6),
        "LB" => (33.9, 35.5),
        "LI" => (47.1, 9.5),
        "LK" => (6.9, 79.9),
        "LT" => (54.7, 25.3),
        "LU" => (49.6, 6.1),
        "LV" => (56.9, 24.1),
        "LY" => (32.9, 13.2),
        "MA" => (33.6, -7.6),
        "MC" => (43.7, 7.4),
        "MD" => (47.0, 28.9),
        "ME" => (42.4, 19.3),
        "MK" => (42.0, 21.4),
        "MM" => (16.8, 96.2),
        "MN" => (47.9, 106.9),
        "MO" => (22.2, 113.5),
        "MT" => (35.9, 14.5),
        "MU" => (-20.2, 57.5),
        "MX" => (19.4, -99.1),
        "MY" => (3.1, 101.7),
        "MZ" => (-25.9, 32.6),
        "NG" => (6.5, 3.4),
        "NL" => (52.4, 4.9),
        "NO" => (59.9, 10.7),
        "NP" => (27.7, 85.3),
        "NZ" => (-36.8, 174.8),
        "OM" => (23.6, 58.4),
        "PA" => (9.0, -79.5),
        "PE" => (-12.0, -77.0),
        "PH" => (14.6, 121.0),
        "PK" => (33.7, 73.1),
        "PL" => (52.2, 21.0),
        "PR" => (18.5, -66.1),
        "PT" => (38.7, -9.1),
        "PY" => (-25.3, -57.6),
        "QA" => (25.3, 51.5),
        "RO" => (44.4, 26.1),
        "RS" => (44.8, 20.5),
        "RU" => (55.8, 37.6),
        "RW" => (-1.9, 30.1),
        "SA" => (24.7, 46.7),
        "SE" => (59.3, 18.1),
        "SG" => (1.3, 103.8),
        "SI" => (46.1, 14.5),
        "SK" => (48.1, 17.1),
        "SN" => (14.7, -17.4),
        "SV" => (13.7, -89.2),
        "TH" => (13.8, 100.5),
        "TN" => (36.8, 10.2),
        "TR" => (41.0, 29.0),
        "TW" => (25.0, 121.5),
        "TZ" => (-6.8, 39.3),
        "UA" => (50.4, 30.5),
        "US" => (39.8, -98.6),
        "UY" => (-34.9, -56.2),
        "UZ" => (41.3, 69.2),
        "VE" => (10.5, -66.9),
        "VN" => (21.0, 105.8),
        "ZA" => (-26.2, 28.0),
        _ => return None,
    };
    Some(coords)
}

/// Maps ISO-3166 alpha-2 country codes to clean canonical English names so Mullvad,
/// PIA, and Proton VPN servers in the same country merge under one unified heading.
pub fn canonical_country_name(code: &str, fallback: &str) -> String {
    let upper = code.trim().to_ascii_uppercase();
    let name = match upper.as_str() {
        "AD" => "Andorra",
        "AE" => "United Arab Emirates",
        "AF" => "Afghanistan",
        "AG" => "Antigua & Barbuda",
        "AI" => "Anguilla",
        "AL" => "Albania",
        "AM" => "Armenia",
        "AO" => "Angola",
        "AQ" => "Antarctica",
        "AR" => "Argentina",
        "AS" => "American Samoa",
        "AT" => "Austria",
        "AU" => "Australia",
        "AW" => "Aruba",
        "AX" => "Åland Islands",
        "AZ" => "Azerbaijan",
        "BA" => "Bosnia & Herzegovina",
        "BB" => "Barbados",
        "BD" => "Bangladesh",
        "BE" => "Belgium",
        "BF" => "Burkina Faso",
        "BG" => "Bulgaria",
        "BH" => "Bahrain",
        "BI" => "Burundi",
        "BJ" => "Benin",
        "BL" => "Saint Barthélemy",
        "BM" => "Bermuda",
        "BN" => "Brunei",
        "BO" => "Bolivia",
        "BQ" => "Caribbean Netherlands",
        "BR" => "Brazil",
        "BS" => "Bahamas",
        "BT" => "Bhutan",
        "BW" => "Botswana",
        "BY" => "Belarus",
        "BZ" => "Belize",
        "CA" => "Canada",
        "CC" => "Cocos Islands",
        "CD" => "DR Congo",
        "CF" => "Central African Republic",
        "CG" => "Republic of the Congo",
        "CH" => "Switzerland",
        "CI" => "Côte d'Ivoire",
        "CK" => "Cook Islands",
        "CL" => "Chile",
        "CM" => "Cameroon",
        "CN" => "China",
        "CO" => "Colombia",
        "CR" => "Costa Rica",
        "CU" => "Cuba",
        "CV" => "Cape Verde",
        "CW" => "Curaçao",
        "CX" => "Christmas Island",
        "CY" => "Cyprus",
        "CZ" => "Czech Republic",
        "DE" => "Germany",
        "DJ" => "Djibouti",
        "DK" => "Denmark",
        "DM" => "Dominica",
        "DO" => "Dominican Republic",
        "DZ" => "Algeria",
        "EC" => "Ecuador",
        "EE" => "Estonia",
        "EG" => "Egypt",
        "EH" => "Western Sahara",
        "ER" => "Eritrea",
        "ES" => "Spain",
        "ET" => "Ethiopia",
        "FI" => "Finland",
        "FJ" => "Fiji",
        "FK" => "Falkland Islands",
        "FM" => "Micronesia",
        "FO" => "Faroe Islands",
        "FR" => "France",
        "GA" => "Gabon",
        "GB" | "UK" => "United Kingdom",
        "GD" => "Grenada",
        "GE" => "Georgia",
        "GF" => "French Guiana",
        "GG" => "Guernsey",
        "GH" => "Ghana",
        "GI" => "Gibraltar",
        "GL" => "Greenland",
        "GM" => "Gambia",
        "GN" => "Guinea",
        "GP" => "Guadeloupe",
        "GQ" => "Equatorial Guinea",
        "GR" => "Greece",
        "GT" => "Guatemala",
        "GU" => "Guam",
        "GW" => "Guinea-Bissau",
        "GY" => "Guyana",
        "HK" => "Hong Kong",
        "HN" => "Honduras",
        "HR" => "Croatia",
        "HT" => "Haiti",
        "HU" => "Hungary",
        "ID" => "Indonesia",
        "IE" => "Ireland",
        "IL" => "Israel",
        "IM" => "Isle of Man",
        "IN" => "India",
        "IO" => "British Indian Ocean Territory",
        "IQ" => "Iraq",
        "IR" => "Iran",
        "IS" => "Iceland",
        "IT" => "Italy",
        "JE" => "Jersey",
        "JM" => "Jamaica",
        "JO" => "Jordan",
        "JP" => "Japan",
        "KE" => "Kenya",
        "KG" => "Kyrgyzstan",
        "KH" => "Cambodia",
        "KI" => "Kiribati",
        "KM" => "Comoros",
        "KN" => "Saint Kitts & Nevis",
        "KP" => "North Korea",
        "KR" => "South Korea",
        "KW" => "Kuwait",
        "KY" => "Cayman Islands",
        "KZ" => "Kazakhstan",
        "LA" => "Laos",
        "LB" => "Lebanon",
        "LC" => "Saint Lucia",
        "LI" => "Liechtenstein",
        "LK" => "Sri Lanka",
        "LR" => "Liberia",
        "LS" => "Lesotho",
        "LT" => "Lithuania",
        "LU" => "Luxembourg",
        "LV" => "Latvia",
        "LY" => "Libya",
        "MA" => "Morocco",
        "MC" => "Monaco",
        "MD" => "Moldova",
        "ME" => "Montenegro",
        "MF" => "Saint Martin",
        "MG" => "Madagascar",
        "MH" => "Marshall Islands",
        "MK" => "North Macedonia",
        "ML" => "Mali",
        "MM" => "Myanmar",
        "MN" => "Mongolia",
        "MO" => "Macau",
        "MP" => "Northern Mariana Islands",
        "MQ" => "Martinique",
        "MR" => "Mauritania",
        "MS" => "Montserrat",
        "MT" => "Malta",
        "MU" => "Mauritius",
        "MV" => "Maldives",
        "MW" => "Malawi",
        "MX" => "Mexico",
        "MY" => "Malaysia",
        "MZ" => "Mozambique",
        "NA" => "Namibia",
        "NC" => "New Caledonia",
        "NE" => "Niger",
        "NF" => "Norfolk Island",
        "NG" => "Nigeria",
        "NI" => "Nicaragua",
        "NL" => "Netherlands",
        "NO" => "Norway",
        "NP" => "Nepal",
        "NR" => "Nauru",
        "NU" => "Niue",
        "NZ" => "New Zealand",
        "OM" => "Oman",
        "PA" => "Panama",
        "PE" => "Peru",
        "PF" => "French Polynesia",
        "PG" => "Papua New Guinea",
        "PH" => "Philippines",
        "PK" => "Pakistan",
        "PL" => "Poland",
        "PM" => "Saint Pierre & Miquelon",
        "PN" => "Pitcairn Islands",
        "PR" => "Puerto Rico",
        "PS" => "Palestine",
        "PT" => "Portugal",
        "PW" => "Palau",
        "PY" => "Paraguay",
        "QA" => "Qatar",
        "RE" => "Réunion",
        "RO" => "Romania",
        "RS" => "Serbia",
        "RU" => "Russia",
        "RW" => "Rwanda",
        "SA" => "Saudi Arabia",
        "SB" => "Solomon Islands",
        "SC" => "Seychelles",
        "SD" => "Sudan",
        "SE" => "Sweden",
        "SG" => "Singapore",
        "SH" => "Saint Helena",
        "SI" => "Slovenia",
        "SJ" => "Svalbard & Jan Mayen",
        "SK" => "Slovakia",
        "SL" => "Sierra Leone",
        "SM" => "San Marino",
        "SN" => "Senegal",
        "SO" => "Somalia",
        "SR" => "Suriname",
        "SS" => "South Sudan",
        "ST" => "São Tomé & Príncipe",
        "SV" => "El Salvador",
        "SX" => "Sint Maarten",
        "SY" => "Syria",
        "SZ" => "Eswatini",
        "TC" => "Turks & Caicos Islands",
        "TD" => "Chad",
        "TG" => "Togo",
        "TH" => "Thailand",
        "TJ" => "Tajikistan",
        "TK" => "Tokelau",
        "TL" => "Timor-Leste",
        "TM" => "Turkmenistan",
        "TN" => "Tunisia",
        "TO" => "Tonga",
        "TR" => "Turkey",
        "TT" => "Trinidad & Tobago",
        "TV" => "Tuvalu",
        "TW" => "Taiwan",
        "TZ" => "Tanzania",
        "UA" => "Ukraine",
        "UG" => "Uganda",
        "US" => "United States",
        "UY" => "Uruguay",
        "UZ" => "Uzbekistan",
        "VA" => "Vatican City",
        "VC" => "Saint Vincent & the Grenadines",
        "VE" => "Venezuela",
        "VG" => "British Virgin Islands",
        "VI" => "U.S. Virgin Islands",
        "VN" => "Vietnam",
        "VU" => "Vanuatu",
        "WF" => "Wallis & Futuna",
        "WS" => "Samoa",
        "XK" => "Kosovo",
        "YE" => "Yemen",
        "YT" => "Mayotte",
        "ZA" => "South Africa",
        "ZM" => "Zambia",
        "ZW" => "Zimbabwe",
        _ => return fallback.trim().to_string(),
    };
    name.to_string()
}

/// Normalizes a PIA region display name into a clean city/region label.
/// Example: `"US New York"` -> `"New York"`, `"DE Berlin"` -> `"Berlin"`, `"Switzerland"` -> `"Switzerland"`.
pub fn normalize_pia_city(country_code: &str, region_name: &str) -> String {
    let trimmed = region_name.trim();
    let cc = country_code.trim().to_ascii_uppercase();

    let prefixes = [
        format!("{cc} "),
        if cc == "GB" {
            "UK ".to_string()
        } else {
            String::new()
        },
    ];

    for p in prefixes.iter().filter(|p| !p.is_empty()) {
        if let Some(rest) = trimmed.strip_prefix(p.as_str()) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }

    if let Some((_, right)) = trimmed.split_once(" - ") {
        let right = right.trim();
        if !right.is_empty() {
            return right.to_string();
        }
    }

    trimmed.to_string()
}

#[derive(Debug, Clone)]
pub struct CityGroup {
    pub city: String,
    pub country_code: String,
    pub country_name: String,
    pub has_mullvad: bool,
    pub has_pia: bool,
    pub has_proton: bool,
    pub relays: Vec<Relay>,
}

#[derive(Debug, Clone)]
pub struct CountryGroup {
    pub country_code: String,
    pub country_name: String,
    pub has_mullvad: bool,
    pub has_pia: bool,
    pub has_proton: bool,
    pub total_relays: usize,
    pub cities: Vec<CityGroup>,
}

/// Unified Relay server catalog combining Mullvad, PIA, and Proton VPN relays.
#[derive(Debug, Clone, Default)]
pub struct ServerCatalog {
    pub relays: Vec<Relay>,
    pub mullvad_count: usize,
    pub pia_count: usize,
    pub proton_count: usize,
}

impl ServerCatalog {
    pub fn merge(mullvad: Vec<Relay>, pia: Vec<Relay>, proton: Vec<Relay>) -> Self {
        let mullvad_count = mullvad.len();
        let pia_count = pia.len();
        let proton_count = proton.len();
        let mut relays = Vec::with_capacity(mullvad_count + pia_count + proton_count);
        relays.extend(mullvad);
        relays.extend(pia);
        relays.extend(proton);
        relays.sort_by(|a, b| {
            a.country_name
                .cmp(&b.country_name)
                .then_with(|| a.city.cmp(&b.city))
                .then_with(|| a.provider.display_name().cmp(b.provider.display_name()))
                .then_with(|| a.display_label.cmp(&b.display_label))
        });
        Self {
            relays,
            mullvad_count,
            pia_count,
            proton_count,
        }
    }

    pub fn from_providers(mullvad: Vec<Relay>, pia: Vec<Relay>, proton: Vec<Relay>) -> Self {
        Self::merge(mullvad, pia, proton)
    }

    pub fn is_empty(&self) -> bool {
        self.relays.is_empty()
    }

    pub fn total_count(&self) -> usize {
        self.relays.len()
    }

    pub fn find_by_id(&self, id: &str) -> Option<&Relay> {
        self.relays.iter().find(|r| r.id == id)
    }

    /// Returns all sibling servers in the same PIA region (for fallback if one server rejects `/addKey`).
    pub fn pia_region_siblings(&self, relay: &Relay) -> Vec<Relay> {
        let Some(region_id) = &relay.pia_region_id else {
            return vec![relay.clone()];
        };
        let mut list: Vec<Relay> = self
            .relays
            .iter()
            .filter(|r| r.provider == Provider::Pia && r.pia_region_id.as_ref() == Some(region_id))
            .cloned()
            .collect();
        if let Some(pos) = list.iter().position(|r| r.id == relay.id) {
            list.swap(0, pos);
        }
        list
    }

    pub fn visible_count(
        &self,
        allow_mullvad: bool,
        allow_pia: bool,
        allow_proton: bool,
    ) -> usize {
        (if allow_mullvad { self.mullvad_count } else { 0 })
            + (if allow_pia { self.pia_count } else { 0 })
            + (if allow_proton { self.proton_count } else { 0 })
    }

    /// Builds a filtered, searched hierarchical `Country -> City -> Relay` tree across all providers.
    pub fn grouped(&self, filter: ProviderFilter, query: &str) -> Vec<CountryGroup> {
        self.grouped_allowed(filter, query, true, true, true)
    }

    /// Builds a filtered, searched hierarchical `Country -> City -> Relay` tree restricted
    /// strictly to providers the user is currently logged into.
    pub fn grouped_allowed(
        &self,
        filter: ProviderFilter,
        query: &str,
        allow_mullvad: bool,
        allow_pia: bool,
        allow_proton: bool,
    ) -> Vec<CountryGroup> {
        let q = query.trim().to_ascii_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();

        let mut countries: BTreeMap<(String, String), BTreeMap<String, Vec<Relay>>> =
            BTreeMap::new();

        for relay in &self.relays {
            let allowed = match relay.provider {
                Provider::Mullvad => allow_mullvad,
                Provider::Pia => allow_pia,
                Provider::Proton => allow_proton,
            };
            if !allowed || !filter.matches(relay.provider) {
                continue;
            }
            if !terms.is_empty() && !matches_query(relay, &terms) {
                continue;
            }
            countries
                .entry((relay.country_name.clone(), relay.country_code.clone()))
                .or_default()
                .entry(relay.city.clone())
                .or_default()
                .push(relay.clone());
        }

        countries
            .into_iter()
            .map(|((country_name, country_code), city_map)| {
                let mut has_mullvad = false;
                let mut has_pia = false;
                let mut has_proton = false;
                let mut total_relays = 0;

                let cities: Vec<CityGroup> = city_map
                    .into_iter()
                    .map(|(city, mut relays)| {
                        // Place standard single-hop relays before Proton Secure Core / Tor exits
                        relays.sort_by_key(|r| (!r.is_standard_routing(), std::cmp::Reverse(r.weight)));
                        let city_mv = relays.iter().any(|r| r.provider == Provider::Mullvad);
                        let city_pia = relays.iter().any(|r| r.provider == Provider::Pia);
                        let city_proton = relays.iter().any(|r| r.provider == Provider::Proton);
                        has_mullvad |= city_mv;
                        has_pia |= city_pia;
                        has_proton |= city_proton;
                        total_relays += relays.len();
                        CityGroup {
                            city,
                            country_code: country_code.clone(),
                            country_name: country_name.clone(),
                            has_mullvad: city_mv,
                            has_pia: city_pia,
                            has_proton: city_proton,
                            relays,
                        }
                    })
                    .collect();

                CountryGroup {
                    country_code,
                    country_name,
                    has_mullvad,
                    has_pia,
                    has_proton,
                    total_relays,
                    cities,
                }
            })
            .collect()
    }

    /// Picks a weighted-random relay from a slice of candidates, preferring providers
    /// the user is currently logged into.
    pub fn pick_relay(
        relays: &[Relay],
        has_mv: bool,
        has_pia: bool,
        has_proton: bool,
    ) -> Option<Relay> {
        let all_allowed: Vec<&Relay> = relays
            .iter()
            .filter(|r| match r.provider {
                Provider::Mullvad => has_mv,
                Provider::Pia => has_pia,
                Provider::Proton => has_proton,
            })
            .collect();
        let standard_pool: Vec<&Relay> = all_allowed
            .iter()
            .copied()
            .filter(|r| r.is_standard_routing())
            .collect();
        let pool = if standard_pool.is_empty() {
            all_allowed
        } else {
            standard_pool
        };

        if pool.is_empty() {
            return None;
        }

        let total_weight: u64 = pool.iter().map(|r| r.weight.max(1) as u64).sum();
        let mut pick = rand::thread_rng().gen_range(0..total_weight);
        for relay in &pool {
            let w = relay.weight.max(1) as u64;
            if pick < w {
                return Some((*relay).clone());
            }
            pick -= w;
        }
        pool.first().cloned().cloned()
    }
}

fn matches_query(relay: &Relay, terms: &[&str]) -> bool {
    let haystack = format!(
        "{} {} {} {} {} {} {} {} {}",
        relay.country_name,
        relay.country_code,
        relay.city,
        relay.hostname,
        relay.display_label,
        relay.provider.display_name(),
        relay.provider.full_name(),
        if relay.port_forward {
            "port forward pf"
        } else {
            ""
        },
        if relay.owned {
            "owned ram"
        } else if relay.daita {
            "daita"
        } else {
            ""
        }
    )
    .to_ascii_lowercase();

    terms.iter().all(|t| haystack.contains(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn sample_relay(id: &str, provider: Provider, cc: &str, city: &str) -> Relay {
        Relay {
            id: id.into(),
            provider,
            country_code: cc.into(),
            country_name: canonical_country_name(cc, cc),
            city: city.into(),
            hostname: id.into(),
            display_label: id.into(),
            ipv4_addr: Ipv4Addr::new(1, 2, 3, 4),
            ipv6_addr: None,
            default_port: 51820,
            public_key: None,
            pia_region_id: None,
            pia_cn: None,
            latitude: None,
            longitude: None,
            owned: false,
            daita: false,
            port_forward: provider == Provider::Pia,
            geo_located: false,
            secure_core: false,
            tor: false,
            hosting_provider: None,
            weight: 100,
        }
    }

    #[test]
    fn merges_mullvad_pia_and_proton_under_same_country() {
        let mv = vec![sample_relay(
            "mullvad:us-nyc-wg-001",
            Provider::Mullvad,
            "US",
            "New York, NY",
        )];
        let pia = vec![sample_relay(
            "pia:us_nyc:s1",
            Provider::Pia,
            "US",
            "New York",
        )];
        let proton = vec![sample_relay(
            "proton:US-NY#1",
            Provider::Proton,
            "US",
            "New York",
        )];
        let catalog = ServerCatalog::merge(mv, pia, proton);
        let groups = catalog.grouped(ProviderFilter::All, "");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].country_name, "United States");
        assert!(groups[0].has_mullvad);
        assert!(groups[0].has_pia);
        assert!(groups[0].has_proton);
        assert_eq!(groups[0].total_relays, 3);

        let picked = ServerCatalog::pick_relay(&catalog.relays, false, false, true)
            .expect("should pick proton relay");
        assert_eq!(picked.provider, Provider::Proton);
    }

    #[test]
    fn normalizes_pia_city_prefixes() {
        assert_eq!(normalize_pia_city("US", "US New York"), "New York");
        assert_eq!(normalize_pia_city("GB", "UK London"), "London");
        assert_eq!(normalize_pia_city("CH", "Switzerland"), "Switzerland");
    }

    #[test]
    fn prefers_standard_relays_over_tor_and_secure_core() {
        let mut tor = sample_relay("proton:DE#1-TOR", Provider::Proton, "DE", "Frankfurt");
        tor.tor = true;
        tor.weight = 99;
        let mut sc = sample_relay("proton:CH-DE#1", Provider::Proton, "DE", "Frankfurt");
        sc.secure_core = true;
        sc.weight = 98;
        let mut std_relay = sample_relay("proton:DE#42", Provider::Proton, "DE", "Frankfurt");
        std_relay.weight = 40;

        let catalog = ServerCatalog::merge(vec![], vec![], vec![tor.clone(), sc.clone(), std_relay.clone()]);
        let grouped = catalog.grouped(ProviderFilter::All, "");
        assert_eq!(grouped[0].cities[0].relays[0].id, "proton:DE#42");

        for _ in 0..10 {
            let picked = ServerCatalog::pick_relay(&catalog.relays, false, false, true).unwrap();
            assert_eq!(picked.id, "proton:DE#42");
        }

        let reps = crate::ping::select_representative_targets(
            &catalog.relays,
            false,
            false,
            true,
            ProviderFilter::All,
        );
        assert_eq!(reps.len(), 1);
        assert_eq!(reps[0].0, "proton:DE#42");
    }
}
