//! Distance Sound (`[VERA] DistanceSound=`): VERA's own layer over the
//! original's volume rule, on by default.
//!
//! The original fades a sound past the edge of the view and changes nothing
//! else about it. With the setting on:
//! - a sound past the edge also loses its treble, so a fight off the screen
//!   turns into dull thuds;
//! - zooming out makes the battle quieter and a little duller, and zooming in
//!   past the normal view makes it a little louder;
//! - a loud blast the player saw go off carries on past its `Range=` as a low
//!   rumble. It is only louder, not more important: it ranks by the volume the
//!   original gives it, and under every other sound where that is none.
//!
//! Sounds with no place on the map (unit replies, EVA, the interface), cues
//! for one player alone (the repair wrench's click) and `Type=GLOBAL` ones,
//! which the original plays everywhere, keep their sound. With the setting
//! off, nothing here touches a sample or a volume.

use super::{
    MIN_VOLUME_CUTOFF, PAN_CENTRE, RANGE_MULTIPLIER, SpatialGain, SpatialListener, SpatialSource,
    VOLUME_SCALE, spatial_gain,
};
use crate::rules::sound_ini::{SoundEntry, control, sound_type};

/// The treble of a sound with nothing taken off. Retail samples run at 22 kHz
/// and hold nothing above half of that.
const OPEN_HZ: f32 = 11_025.0;
/// The most that comes off, down to about 560 Hz. Any lower and a laptop's
/// speakers would play nothing at all.
const MOST_OCTAVES: f32 = 4.3;
/// Octaves lost one cell past the edge of the view. The loss grows with the
/// square root of the distance, so leaving the screen is heard at once.
const OCTAVES_PAST_EDGE: f32 = 1.2;
/// Octaves lost each time the zoom halves.
const OCTAVES_PER_ZOOM_OUT: f32 = 0.9;
/// Decibels lost each time the zoom halves from the normal view.
const ZOOM_OUT_DB: f32 = 5.0;
/// Decibels won each time it doubles past the normal view.
const ZOOM_IN_DB: f32 = 1.5;
/// How many cells past the view a blast the player saw still carries: about
/// twice the reach the original gives nearly every sound.
const RUMBLE_CELLS: i32 = 22;
/// The rumble's volume at the edge of the view, on `Volume=`'s scale (10 dB
/// per halving). It fades to nothing over [`RUMBLE_CELLS`].
const RUMBLE_VOLUME: f32 = 0.6;
/// The least `Volume=` a blast carries with: 45 of 100. The original gives its
/// explosions, wrecks and crashes 50 and up, and the small things that play
/// along with them (flying shards, a shell off an iron curtain) 40 and down.
const CARRYING_VOLUME: i32 = VOLUME_SCALE * 45 / 100;

/// What Distance Sound does to one sound with a place on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    /// Octaves of treble taken off for how far past the view it plays.
    octaves: f32,
    /// A blast the player saw go off. It keeps its longer reach while it
    /// plays, whatever becomes of whoever saw it.
    pub(super) seen_blast: bool,
    /// What the original gives a blast whose rumble is louder, on the scale
    /// of [`SpatialGain::volume_linear`]; 0 where it would be silent.
    pub(super) original: Option<i32>,
}

impl Distance {
    /// A sound at view-relative pixel `client` against a view of `view`
    /// world pixels, measured past the edge as the original's fade is.
    pub(super) fn of(client: (i32, i32), view: (f32, f32)) -> Self {
        let past = |at: i32, size: f32| ((at as f32 - size * 0.5).abs() - size * 0.5).max(0.0);
        let pixels = past(client.0, view.0).max(past(client.1, view.1) * 2.0);
        Self {
            octaves: OCTAVES_PAST_EDGE * (pixels / RANGE_MULTIPLIER as f32).sqrt(),
            seen_blast: false,
            original: None,
        }
    }
}

/// Whether a blast with this sound is one that carries: a loud one that plays
/// once and fades with the distance from the view.
pub fn blast_carries(entry: &SoundEntry) -> bool {
    entry.volume_linear >= CARRYING_VOLUME
        && entry.range > 0
        && entry.control & control::LOOP == 0
        && entry.type_flags & (sound_type::GLOBAL | sound_type::LOCAL) == 0
}

/// The original's `gain` for a blast the player saw go off, or its rumble
/// where that is louder. The rumble keeps the original's volume beside its own.
pub fn blast_gain(
    gain: Option<SpatialGain>,
    source: SpatialSource,
    screen_x: f32,
    screen_y: f32,
    listener: &SpatialListener,
) -> Option<SpatialGain> {
    let louder = rumble(source, screen_x, screen_y, listener)
        .filter(|rumble| gain.is_none_or(|gain| gain.volume < rumble.volume));
    let mut blast = louder.or(gain)?;
    if let Some(distance) = &mut blast.distance {
        distance.seen_blast = true;
        distance.original = louder.map(|_| gain.map_or(0, |gain| gain.volume_linear()));
    }
    Some(blast)
}

/// What is left of a blast out to [`RUMBLE_CELLS`] past the view.
fn rumble(
    source: SpatialSource,
    screen_x: f32,
    screen_y: f32,
    listener: &SpatialListener,
) -> Option<SpatialGain> {
    let far = SpatialSource {
        range_cells: source.range_cells.max(RUMBLE_CELLS),
        ..source
    };
    let mut rumble = spatial_gain(far, screen_x, screen_y, listener, false)?;
    rumble.volume *= RUMBLE_VOLUME;
    // Low sounds reach both ears: keep the side, but not all in one of them.
    rumble.pan = PAN_CENTRE + (rumble.pan - PAN_CENTRE) * 3 / 5;
    (f64::from(rumble.volume) >= MIN_VOLUME_CUTOFF).then_some(rumble)
}

/// What the camera's height does to every sound with a place on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraHeight {
    gain: f32,
    octaves: f32,
}

impl CameraHeight {
    pub fn at_zoom(zoom: f32) -> Self {
        // Halvings of the zoom from the normal view; negative when zoomed in.
        let out = -zoom.max(f32::EPSILON).log2();
        let db = out * if out > 0.0 { -ZOOM_OUT_DB } else { -ZOOM_IN_DB };
        Self {
            gain: 10.0_f32.powf(db / 20.0),
            octaves: OCTAVES_PER_ZOOM_OUT * out.max(0.0),
        }
    }
}

/// What becomes of a sound as it plays: the factor on its loudness, after every
/// volume of the original's, and the octaves of treble to take off.
///
/// `camera` is `None` with the setting off. A sound that started before it was
/// switched off is the original's again at once, and the original would not
/// play one it gives no volume.
pub(super) fn shape(camera: Option<CameraHeight>, distance: Option<Distance>) -> (f32, f32) {
    match (distance, camera) {
        (None, _) => (1.0, 0.0),
        (Some(distance), None) if distance.original == Some(0) => (0.0, 0.0),
        (Some(_), None) => (1.0, 0.0),
        (Some(distance), Some(camera)) => (
            camera.gain,
            (distance.octaves + camera.octaves).min(MOST_OCTAVES),
        ),
    }
}

/// Takes the treble off one playing sound: two one-pole low-passes in a row
/// for each ear. They never ring and stay steady while the cutoff moves.
pub(super) struct LowPass {
    /// What `target` was worked out from.
    tuned: (f32, u32),
    /// How far each sample moves the filter: 1 is wide open and leaves the
    /// samples exactly as they are.
    target: f32,
    current: f32,
    ears: [[f32; 2]; 2],
    started: bool,
}

/// Share of the way to a new cutoff covered per frame: two thirds of it takes
/// about 25 ms.
const GLIDE: f32 = 0.002;

impl LowPass {
    pub(super) const OPEN: Self = Self {
        tuned: (0.0, 0),
        target: 1.0,
        current: 1.0,
        ears: [[0.0; 2]; 2],
        started: false,
    };

    /// Head for `octaves` below [`OPEN_HZ`]. A sound that has not started
    /// yet starts there; a playing one glides, so nothing clicks.
    pub(super) fn tune(&mut self, octaves: f32, sample_rate: u32) {
        if self.tuned == (octaves, sample_rate) {
            return;
        }
        self.tuned = (octaves, sample_rate);
        self.target = if octaves > 0.0 {
            let cutoff = OPEN_HZ * (-octaves).exp2();
            1.0 - (-std::f32::consts::TAU * cutoff / sample_rate as f32).exp()
        } else {
            1.0
        };
        if !self.started {
            self.current = self.target;
        }
    }

    pub(super) fn pass(&mut self, ear: usize, sample: f32) -> f32 {
        self.started = true;
        if ear == 0 && self.current != self.target {
            self.current += (self.target - self.current) * GLIDE;
            if (self.target - self.current).abs() < 0.001 {
                self.current = self.target;
            }
        }
        let [first, second] = &mut self.ears[ear.min(1)];
        if self.current >= 1.0 {
            (*first, *second) = (sample, sample);
            return sample;
        }
        *first += (sample - *first) * self.current;
        *second += (*first - *second) * self.current;
        *second
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::sound_ini::SoundRegistry;

    const VIEW: (f32, f32) = (1200.0, 900.0);
    const BLAST: SpatialSource = SpatialSource {
        range_cells: 10,
        type_flags: sound_type::SCREEN,
        min_volume: 0.5,
    };

    /// `BLAST` this many cells past the right edge of the view, as the
    /// original plays it and as a blast the player saw.
    fn past_edge(cells: i32, distance_sound: bool) -> [Option<SpatialGain>; 2] {
        let listener = SpatialListener {
            tactical_width: VIEW.0 as i32,
            tactical_height: VIEW.1 as i32,
            origin_x: 0.0,
            origin_y: 0.0,
            zoom: 1.0,
            distance_sound,
        };
        let (x, y) = (VIEW.0 + (cells * RANGE_MULTIPLIER) as f32, VIEW.1 / 2.0);
        let gain = spatial_gain(BLAST, x, y, &listener, false);
        [gain, blast_gain(gain, BLAST, x, y, &listener)]
    }

    fn octaves(x: i32, y: i32) -> f32 {
        Distance::of((x, y), VIEW).octaves
    }

    /// The setting adds to the original's volume and pan and never replaces
    /// them; off, it adds nothing.
    #[test]
    fn a_sound_keeps_the_originals_volume_and_pan() {
        for cells in [-5, 0, 5, 9, 10, 20] {
            let ([off, _], [on, _]) = (past_edge(cells, false), past_edge(cells, true));
            assert_eq!(off.and_then(|gain| gain.distance), None);
            assert_eq!(on.is_some(), cells < 10, "{cells}");
            assert!(on.is_none_or(|gain| gain.distance.is_some()));
            assert_eq!(
                on.map(|gain| (gain.volume, gain.pan)),
                off.map(|gain| (gain.volume, gain.pan))
            );
        }
    }

    #[test]
    fn treble_goes_with_the_distance_past_the_edge() {
        for on_screen in [(600, 450), (0, 0), (1200, 900)] {
            assert_eq!(octaves(on_screen.0, on_screen.1), 0.0);
        }
        // One cell is 60 pixels across and 30 down, as the original counts.
        for one_cell in [(1260, 450), (-60, 450), (600, 930), (600, -30)] {
            assert_eq!(octaves(one_cell.0, one_cell.1), OCTAVES_PAST_EDGE);
        }
        assert!((octaves(1200 + 4 * 60, 450) - 2.0 * OCTAVES_PAST_EDGE).abs() < 1e-5);
    }

    /// On the screen a blast is the original's. Past its range it goes on as
    /// a rumble that fades, and [`RUMBLE_CELLS`] away it is gone. A rumble
    /// says what the original plays it at, and that is 0 past the range.
    #[test]
    fn a_blast_in_sight_carries_past_its_range() {
        let volumes = |cells| {
            let [original, blast] = past_edge(cells, true);
            let distance = blast.and_then(|gain| gain.distance);
            assert!(distance.is_none_or(|distance| distance.seen_blast));
            let volume = |gain: Option<SpatialGain>| gain.map_or(0.0, |gain| gain.volume);
            let ranked = distance.and_then(|distance| distance.original);
            (volume(original), volume(blast), ranked)
        };
        for cells in [-5, 0, 2, 4] {
            let (original, blast, ranked) = volumes(cells);
            assert_eq!((blast, ranked), (original, None), "{cells}");
        }
        let (original, blast, ranked) = volumes(8);
        assert!(original > 0.0 && blast > original);
        assert_eq!(ranked, Some((original * VOLUME_SCALE as f32) as i32));
        let far = [10, 13, 16, 19].map(volumes);
        assert!(far.iter().all(|far| (far.0, far.2) == (0.0, Some(0))));
        assert!(far.is_sorted_by(|near, far| near.1 > far.1), "{far:?}");
        assert!(far[3].1 > 0.0);
        assert_eq!(volumes(RUMBLE_CELLS), (0.0, 0.0, None));
    }

    #[test]
    fn a_rumble_stays_on_its_side_without_leaving_an_ear_empty() {
        let [_, blast] = past_edge(15, true);
        let pan = blast.expect("a carried blast").pan;
        assert!(pan > PAN_CENTRE && pan < PAN_CENTRE * 2, "{pan}");
    }

    /// Only a loud blast that plays once and has a reach of its own carries.
    #[test]
    fn a_loud_blast_carries_and_a_small_one_does_not() {
        let registry = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=Blast\n1=Quietest\n2=Ping\n3=Fire\n4=Nuke\n5=Middle\n6=Here\n\
             [Blast]\nVolume=90\n[Quietest]\nVolume=50\n[Ping]\nVolume=40\n\
             [Fire]\nVolume=90\nControl=loop\n[Nuke]\nVolume=90\nType=global\n\
             [Middle]\nVolume=90\nType=local\n[Here]\nVolume=90\nRange=0\n",
        ));
        let carries = |name| blast_carries(registry.get(name).expect("listed"));
        assert!(carries("Blast") && carries("Quietest"));
        for name in ["Ping", "Fire", "Nuke", "Middle", "Here"] {
            assert!(!carries(name), "{name}");
        }
    }

    /// Of the original's own, what blows up, falls or collapses carries. The
    /// shards that fly with it do not, nor a shell off an iron curtain. The
    /// nuke plays everywhere as it is.
    #[test]
    fn the_originals_big_blasts_carry() {
        let Some(definitions) = crate::rules::retail_ini_fixture::retail_audio_definitions() else {
            return;
        };
        let carries = |name| blast_carries(definitions.sounds().get(name).expect("a retail sound"));
        for name in [
            "Explosion09",
            "ExplosionBarrel",
            "ExplosionWaterLarge",
            "GenVehicleDie",
            "GenLargeWaterDie",
            "DemoTruckDie",
            "BuildingGenericDie",
            "PowerPlantDie",
            "GenAircraftCrash",
            "KirovCrash",
        ] {
            assert!(carries(name), "{name}");
        }
        for name in ["ExplosionShard", "IronCurtainDeflect", "NukeExplosion"] {
            assert!(!carries(name), "{name}");
        }
    }

    #[test]
    fn the_cameras_height_follows_the_zoom() {
        let far = Distance::of((100_000, 0), VIEW);
        let near = Distance::of((600, 450), VIEW);
        let normal = Some(CameraHeight::at_zoom(1.0));
        assert_eq!(shape(normal, Some(near)), (1.0, 0.0));
        let db = |zoom| 20.0 * CameraHeight::at_zoom(zoom).gain.log10();
        for (zoom, expected) in [
            (0.25, -2.0 * ZOOM_OUT_DB),
            (0.5, -ZOOM_OUT_DB),
            (2.0, ZOOM_IN_DB),
            (4.0, 2.0 * ZOOM_IN_DB),
        ] {
            assert!((db(zoom) - expected).abs() < 1e-3, "{zoom}");
        }
        assert_eq!(CameraHeight::at_zoom(4.0).octaves, 0.0);

        // A sound with no place on the map hears none of it.
        let high = Some(CameraHeight::at_zoom(0.25));
        assert_eq!(shape(high, None), (1.0, 0.0));
        assert_eq!(shape(high, Some(far)).1, MOST_OCTAVES);
    }

    /// Switched off in the middle of a match, a sound already playing is the
    /// original's again. The original would not play one that only carried.
    #[test]
    fn switching_it_off_brings_the_original_back() {
        for (cells, loudness) in [(8, 1.0), (15, 0.0)] {
            let [_, blast] = past_edge(cells, true);
            let distance = blast.and_then(|gain| gain.distance);
            assert!(distance.is_some());
            assert_eq!(shape(None, distance), (loudness, 0.0), "{cells}");
        }
        assert_eq!(shape(None, None), (1.0, 0.0));
    }

    /// The loudest sample of a tone once the filter has settled on it.
    fn filtered(hz: f32, octaves: f32) -> f32 {
        const RATE: u32 = 22_050;
        let mut filter = LowPass::OPEN;
        filter.tune(octaves, RATE);
        (0..RATE)
            .map(|frame| {
                let tone = (std::f32::consts::TAU * hz * frame as f32 / RATE as f32).sin();
                (frame, filter.pass(0, tone).abs())
            })
            .filter(|(frame, _)| *frame > RATE / 2)
            .fold(0.0, |loudest, (_, sample)| loudest.max(sample))
    }

    #[test]
    fn a_far_sound_loses_its_treble_and_keeps_its_bass() {
        assert!(filtered(100.0, MOST_OCTAVES) > 0.9);
        assert!(filtered(4_000.0, MOST_OCTAVES) < 0.05);
        // Nearer, more of it is left.
        assert!(filtered(4_000.0, 1.2) > 4.0 * filtered(4_000.0, MOST_OCTAVES));
    }

    /// Off the filter is not there at all: every sample comes out as it went
    /// in, also once it has opened again.
    #[test]
    fn an_open_filter_changes_no_sample() {
        let samples: Vec<f32> = (0..500)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let mut filter = LowPass::OPEN;
        let mut play = |octaves, times: usize| {
            filter.tune(octaves, 22_050);
            let mut last = Vec::new();
            for _ in 0..times {
                last = samples
                    .iter()
                    .map(|&sample| filter.pass(0, sample))
                    .collect();
            }
            last
        };
        assert_eq!(play(0.0, 1), samples);
        assert_ne!(play(MOST_OCTAVES, 1), samples);
        assert_eq!(play(0.0, 20), samples);
    }

    /// Scrolling away glides: a playing sound never jumps, so nothing clicks.
    #[test]
    fn a_moving_camera_makes_no_click() {
        let mut filter = LowPass::OPEN;
        let mut last = 0.0;
        for step in 0..4_000 {
            let octaves = [0.0, MOST_OCTAVES, 1.0, 0.0][step / 1_000];
            filter.tune(octaves, 22_050);
            let tone = (std::f32::consts::TAU * 200.0 * step as f32 / 22_050.0).sin();
            let sample = filter.pass(0, tone);
            // The tone itself moves by 0.057 at most.
            assert!((sample - last).abs() < 0.07, "{step}: {last} to {sample}");
            last = sample;
        }
    }
}
