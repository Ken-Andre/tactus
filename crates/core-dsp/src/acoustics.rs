use serde::{Deserialize, Serialize};

pub const SPEED_OF_SOUND_M_S: f32 = 343.0;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SpeakerHeadroom {
    pub spl_at_1m: f32,
    pub spl_at_distance: f32,
    pub voltage_rms: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DelayResult {
    pub delay_ms: f32,
    pub delay_samples: u32,
    pub first_comb_null_hz: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AdatBudget {
    pub channels_per_fiber: u32,
    pub total_channels: u32,
    pub smux_active: bool,
    pub mode_label: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RoomModes {
    pub volume_m3: f32,
    pub length_mode1_hz: f32,
    pub width_mode1_hz: f32,
    pub height_mode1_hz: f32,
    pub rt60_est_s: f32,
    pub schroeder_hz: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RoomModesExt {
    pub volume_m3: f32,
    pub length_modes: [f32; 3],
    pub width_modes: [f32; 3],
    pub height_modes: [f32; 3],
    pub rt60_eyring_s: f32,
    pub schroeder_hz: f32,
}

pub fn speaker_headroom(
    watts: f32,
    impedance_ohm: f32,
    sensitivity_db_spl: f32,
    distance_m: f32,
) -> SpeakerHeadroom {
    let w = watts.max(1.0);
    let z = impedance_ohm.max(1.0);
    let d = distance_m.max(0.5);
    let spl_at_1m = sensitivity_db_spl + 10.0 * w.log10();
    let spl_at_distance = spl_at_1m - 20.0 * d.log10();
    let voltage_rms = (w * z).sqrt();
    SpeakerHeadroom {
        spl_at_1m,
        spl_at_distance,
        voltage_rms,
    }
}

pub fn speed_of_sound_c(temp_c: f32) -> f32 {
    331.3 + 0.606 * temp_c.clamp(-20.0, 50.0)
}

pub fn delay_from_distance_m(distance_m: f32, sample_rate: u32) -> DelayResult {
    delay_from_distance_temp(distance_m, 20.0, sample_rate)
}

pub fn delay_from_distance_temp(distance_m: f32, temp_c: f32, sample_rate: u32) -> DelayResult {
    let c = speed_of_sound_c(temp_c);
    let d = distance_m.max(0.0);
    let delay_ms = (d / c) * 1000.0;
    let delay_samples = ((delay_ms * 0.001) * sample_rate.max(8_000) as f32).round() as u32;
    let first_comb_null_hz = c / (2.0 * d.max(0.1));
    DelayResult {
        delay_ms,
        delay_samples,
        first_comb_null_hz,
    }
}

pub fn dbu_to_vrms(dbu: f32) -> f32 {
    0.774_596_7 * 10.0_f32.powf(dbu.clamp(-100.0, 40.0) / 20.0)
}

pub fn dbu_to_dbv(dbu: f32) -> f32 {
    dbu - 2.218_487_5
}

pub fn dbu_to_dbfs(dbu: f32, headroom_dbu: f32) -> f32 {
    dbu - headroom_dbu
}

pub fn speaker_current_amps(watts: f32, impedance_ohm: f32) -> f32 {
    (watts.max(0.0) / impedance_ohm.max(1.0)).sqrt()
}

/// Exact optical ADAT / S-MUX2 / S-MUX4 fiber capacity (`8 @ 48k`, `4 @ 96k`, `2 @ 192k`).
pub fn adat_capacity(sample_rate: u32, fiber_count: u32) -> AdatBudget {
    let (channels_per_fiber, smux_active, mode_label) = if sample_rate > 96_000 {
        (2, true, "S/MUX4 2 ch/fibre")
    } else if sample_rate > 48_000 {
        (4, true, "S/MUX2 4 ch/fibre")
    } else {
        (8, false, "ADAT 8 ch/fibre")
    };
    AdatBudget {
        channels_per_fiber,
        total_channels: channels_per_fiber * fiber_count,
        smux_active,
        mode_label,
    }
}

pub fn room_axial_modes(length_m: f32, width_m: f32, height_m: f32) -> RoomModes {
    let ext = room_axial_modes_ext(length_m, width_m, height_m, 20.0, 0.24);
    RoomModes {
        volume_m3: ext.volume_m3,
        length_mode1_hz: ext.length_modes[0],
        width_mode1_hz: ext.width_modes[0],
        height_mode1_hz: ext.height_modes[0],
        rt60_est_s: ext.rt60_eyring_s,
        schroeder_hz: ext.schroeder_hz,
    }
}

pub fn room_axial_modes_ext(
    length_m: f32,
    width_m: f32,
    height_m: f32,
    temp_c: f32,
    alpha: f32,
) -> RoomModesExt {
    let c = speed_of_sound_c(temp_c);
    let l = length_m.max(1.0);
    let w = width_m.max(1.0);
    let h = height_m.max(1.0);
    let a = alpha.clamp(0.03, 0.85);
    let volume_m3 = l * w * h;
    let surface_m2 = 2.0 * (l * w + l * h + w * h);
    let eyring_denom = (-surface_m2 * (1.0 - a).ln()).max(0.1);
    let rt60_eyring_s = (0.161 * volume_m3 / eyring_denom).clamp(0.15, 8.0);
    let schroeder_hz = 2000.0 * (rt60_eyring_s / volume_m3).sqrt();
    let f1l = c / (2.0 * l);
    let f1w = c / (2.0 * w);
    let f1h = c / (2.0 * h);
    RoomModesExt {
        volume_m3,
        length_modes: [f1l, f1l * 2.0, f1l * 3.0],
        width_modes: [f1w, f1w * 2.0, f1w * 3.0],
        height_modes: [f1h, f1h * 2.0, f1h * 3.0],
        rt60_eyring_s,
        schroeder_hz,
    }
}

/// Returns `(quarter_ms, eighth_ms, dotted_eighth_ms, triplet_ms)` for a given BPM.
pub fn bpm_to_delay_ms(bpm: f32) -> (f32, f32, f32, f32) {
    let q = 60_000.0 / bpm.clamp(20.0, 300.0);
    (q, q * 0.5, q * 0.75, q / 3.0)
}

pub fn wavelength_m(freq_hz: f32, temp_c: f32) -> f32 {
    speed_of_sound_c(temp_c) / freq_hz.max(10.0)
}

/// Approximate copper speaker cable insertion loss in dB (`rho = 0.0172 ohm*mm2/m`, round-trip = 2*L).
pub fn cable_loss_db(length_m: f32, gauge_mm2: f32, impedance_ohm: f32) -> f32 {
    let r_cable = 0.0172 * (2.0 * length_m.max(0.1)) / gauge_mm2.max(0.25);
    let z = impedance_ohm.max(1.0);
    20.0 * ((z + r_cable) / z).log10()
}

pub fn storage_gb_per_hour(channels: u32, sample_rate: u32, bits: u32) -> f32 {
    let bytes_per_sec = channels.max(1) as f64 * sample_rate.max(8_000) as f64 * (bits.max(16) as f64 / 8.0);
    (bytes_per_sec * 3600.0 / (1024.0 * 1024.0 * 1024.0)) as f32
}
