//! Offline reference data and a bounded list of gifts actually observed in
//! this match. The streamer's feed is authoritative for a local gift's price.
use super::{Edit, Preset, Streamer, feed::Gift};
use std::collections::VecDeque;

pub(in crate::app::cheat_panel) const PAGE_SIZE: usize = 10;
const HISTORY_LIMIT: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Catalog,
    Recent,
}

#[derive(Clone)]
pub(in crate::app::cheat_panel) struct Choice {
    pub name: String,
    pub id: Option<u64>,
    pub coins: Option<u32>,
}

impl Choice {
    fn key(&self) -> String {
        self.id
            .map_or_else(|| self.name.clone(), |id| format!("#{id}"))
    }

    pub fn description(&self) -> String {
        match self.id {
            Some(id) if !self.name.is_empty() => format!("{}  #{id}", self.name),
            _ => self.key(),
        }
    }
}

pub(in crate::app::cheat_panel) struct Picker {
    pub source: Source,
    pub query: String,
    pub page: usize,
    rows: Vec<Choice>,
    matches: Vec<usize>,
}

impl Picker {
    fn new(source: Source, gifts: &VecDeque<Choice>) -> Self {
        let rows: Vec<_> = match source {
            Source::Catalog => CATALOG
                .iter()
                .map(|&(id, name, coins)| Choice {
                    name: name.into(),
                    id: Some(id),
                    coins: Some(coins),
                })
                .collect(),
            Source::Recent => gifts.iter().cloned().collect(),
        };
        Self {
            source,
            query: String::new(),
            page: 0,
            matches: (0..rows.len()).collect(),
            rows,
        }
    }

    // Only a query change needs to search the whole list. Painting and
    // pointer movement use the same stable slice until the next edit.
    pub fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.page = 0;
        self.matches.clear();
        for (i, row) in self.rows.iter().enumerate() {
            if query.is_empty()
                || row.name.to_lowercase().contains(&query)
                || row.id.is_some_and(|id| format!("#{id}").contains(&query))
            {
                self.matches.push(i);
            }
        }
    }

    pub fn pages(&self) -> usize {
        self.matches.len().div_ceil(PAGE_SIZE).max(1)
    }

    pub fn visible(&self) -> impl ExactSizeIterator<Item = &Choice> {
        self.matches
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|&i| &self.rows[i])
    }

    pub fn turn(&mut self, delta: i8) {
        let pages = self.pages();
        self.page = (self.page as isize + delta as isize).rem_euclid(pages as isize) as usize;
    }
}

fn lookup(id: u64) -> Option<(&'static str, u32)> {
    CATALOG
        .iter()
        .find(|entry| entry.0 == id)
        .map(|&(_, name, coins)| (name, coins))
}

impl Streamer {
    pub(super) fn remember_gift(&mut self, gift: &Gift) {
        let known = gift.id.and_then(lookup);
        let mut choice = Choice {
            id: gift.id,
            name: gift.name.clone(),
            coins: gift.coins,
        };
        let history = &mut self.recent_gifts;
        if let Some(index) = history.iter().position(|c| match (c.id, gift.id) {
            (Some(a), Some(b)) => a == b,
            (None, None) => c.name.to_lowercase() == gift.name.to_lowercase(),
            _ => false,
        }) && let Some(previous) = history.remove(index)
        {
            if choice.name.is_empty() {
                choice.name = previous.name;
            }
            choice.coins = choice.coins.or(previous.coins);
        }
        if choice.name.is_empty()
            && let Some((name, _)) = known
        {
            choice.name = name.into();
        }
        choice.coins = choice.coins.or_else(|| known.map(|(_, price)| price));
        history.push_front(choice);
        history.truncate(HISTORY_LIMIT);
    }

    pub fn trigger_label(&self, p: &Preset) -> String {
        if let Some(rule) = p.likes {
            return rule.label();
        }
        let Some(id) = p.gift.strip_prefix('#').and_then(|n| n.parse::<u64>().ok()) else {
            return p.gift.clone();
        };
        let known = lookup(id).map(|(name, _)| name);
        let Some(name) = self
            .recent_gifts
            .iter()
            .find(|c| c.id == Some(id) && !c.name.is_empty())
            .map(|c| c.name.as_str())
            .or(known)
        else {
            return p.gift.clone();
        };
        // Two differently priced gifts can share one name. Keep the ID
        // first in narrow columns and in the guide copied to chat.
        if known != Some(name)
            || CATALOG
                .iter()
                .any(|&(other, label, _)| other != id && label.eq_ignore_ascii_case(name))
            || self
                .rows
                .iter()
                .any(|row| row.gift.eq_ignore_ascii_case(name))
        {
            format!("{} {name}", p.gift)
        } else {
            name.into()
        }
    }

    pub(super) fn browse(&mut self, source: Source) {
        self.dashboard.dismiss();
        self.dashboard.picker = Some(Picker::new(source, &self.recent_gifts));
    }

    // Never overwrite the currently selected unrelated preset. Reopen a
    // matching rule or start an unsaved one with a usable effect.
    pub(super) fn pick_gift(&mut self, slot: usize) {
        let Some(choice) = self
            .dashboard
            .picker
            .as_ref()
            .and_then(|p| p.visible().nth(slot))
            .cloned()
        else {
            return;
        };
        self.choose_gift(choice);
    }

    pub(super) fn choose_gift(&mut self, choice: Choice) {
        let key = choice.key();
        let existing = self.rows.iter().position(|p| p.gift == key).or_else(|| {
            self.rows.iter().position(|p| {
                !choice.name.is_empty() && p.gift.to_lowercase() == choice.name.to_lowercase()
            })
        });
        if existing != self.selected || self.edit.likes {
            self.select(existing);
        }
        if self.edit.unit.is_empty() && self.edit.effect.is_units() {
            self.edit.unit = "E1".into();
        }
        self.edit.gift = key;
        self.message = choice.description();
        self.dashboard.dismiss();
    }

    pub(super) fn edit_likes(&mut self) {
        let existing = self.rows.iter().position(|p| p.likes.is_some());
        self.select(existing);
        if existing.is_none() {
            self.edit = Edit {
                likes: true,
                threshold: "100".into(),
                cooldown: "5".into(),
                unit: "HTNK".into(),
                exact_unit: true,
                count: "1".into(),
                ..Edit::default()
            };
        }
        self.dashboard.dismiss();
    }
}

// Common gift IDs, names and reference coin values, with the starter gifts
// first. Source: github.com/antiops/tiktok-trending-data (live-gift-details.json).
const CATALOG: &[(u64, &str, u32)] = &[
    (5655, "Rose", 1),
    (5269, "TikTok", 1),
    (5487, "Finger Heart", 5),
    (5879, "Doughnut", 30),
    (11046, "Galaxy", 1000),
    (6369, "Lion", 29999),
    (7934, "Heart Me", 1),
    (6064, "GG", 1),
    (5827, "Ice Cream Cone", 1),
    (6247, "Heart", 1),
    (6890, "Love you", 1),
    (6788, "Glow Stick", 1),
    (6784, "Cake Slice", 1),
    (9097, "Birthday Cake", 1),
    (165819, "Orange Juice", 1),
    (17480, "Coffee", 1),
    (6246, "Thumbs Up", 1),
    (10602, "White Rose", 1),
    (56560, "My First Rose", 1),
    (13651, "Go Popular", 1),
    (12355, "Club Cheers", 1),
    (6926, "Basketball", 1),
    (6652, "Lightning Bolt", 1),
    (7832, "Blow a kiss", 1),
    (8723, "Rainbow", 1),
    (9087, "Flame heart", 1),
    (10448, "Heart Puff", 1),
    (15232, "You're awesome", 1),
    (15231, "Love you so much", 1),
    (15724, "White Dove", 1),
    (973040, "Starfish", 1),
    (1167779, "Mantap", 1),
    (9139, "Team Bracelet", 2),
    (16709, "Thumbs Up", 2),
    (6416, "Choc Chip Cookie", 5),
    (14786, "Peach", 5),
    (10604, "Tofu", 5),
    (7501, "Hello Traveler", 5),
    (19445, "Name shoutout", 5),
    (12356, "Club Power", 9),
    (9622, "Applause", 9),
    (16690, "Super Popular", 9),
    (8913, "Rosa", 10),
    (9947, "Friendship Necklace", 10),
    (6777, "Whistle", 10),
    (5853, "Gold Boxing Gloves", 10),
    (6560, "Tiny Diny", 10),
    (166996, "I love you", 10),
    (5658, "Perfume", 20),
    (17490, "Capybara", 30),
    (5780, "Bouquet Flower", 30),
    (17826, "Bagel", 35),
    (10300, "Butterfly", 88),
    (6097, "Little Crown", 99),
    (6104, "Cap", 99),
    (5659, "Paper Crane", 99),
    (6427, "Hat and Mustache", 99),
    (6661, "Kiss your Heart", 99),
    (7883, "Guitar", 99),
    (8130, "Like-Pop", 99),
    (12357, "Club Victory", 99),
    (5585, "Confetti", 100),
    (5660, "Hand Heart", 100),
    (6968, "Hand Heart", 100),
    (10994, "Bouquet", 100),
    (10282, "Kiss", 150),
    (5509, "Sunglasses", 199),
    (5586, "Hearts", 199),
    (6671, "Love You", 199),
    (5794, "Coconut", 199),
    (6713, "Cheer For You", 199),
    (16896, "Rose Hand", 199),
    (6007, "Boxing Gloves", 299),
    (6267, "Corgi", 299),
    (9465, "Fruit Friends", 299),
    (8914, "Forever Rosa", 399),
    (5731, "Coral", 499),
    (5712, "Trophy", 500),
    (7168, "Money Gun", 500),
    (7985, "Lion’s Mane", 500),
    (9623, "Mic Drop", 500),
    (5897, "Swan", 699),
    (5978, "Train", 899),
    (6233, "Travel with You", 999),
    (5680, "Disco ball", 1000),
    (6842, "Gerry the Giraffe", 1000),
    (8972, "Glowing Jellyfish", 1000),
    (12277, "Silver Sports Car", 1000),
    (6090, "Fireworks", 1088),
    (8964, "Gaming Chair", 1200),
    (7367, "Diamond Ring", 1500),
    (10382, "Shooting Stars", 1580),
    (8277, "Love Drop", 1800),
    (6820, "Whale Diving", 2150),
    (5774, "Jetski", 2199),
    (5765, "Motorcycle", 2988),
    (8086, "Car Drifting", 3000),
    (6563, "Meteor Shower", 3000),
    (5767, "Private Jet", 4888),
    (6646, "Leon the Kitten", 4888),
    (9500, "Flying Jets", 5000),
    (6089, "Sports Car", 7000),
    (8417, "Octopus", 10000),
    (6149, "Interstellar", 10000),
    (6588, "Spaceship", 13999),
    (8739, "Leopard", 15000),
    (6751, "TikTok Shuttle", 20000),
    (7319, "Phoenix", 25999),
    (8391, "Sam the Whale", 30000),
    (8456, "Zeus", 34000),
    (8582, "TikTok Stars", 39999),
    (9101, "TikTok Universe", 44999),
];
