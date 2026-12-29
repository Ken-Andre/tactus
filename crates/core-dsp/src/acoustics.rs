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

pub fn speaker_current_amps(watts: f32, impedance_ohm: f32) -> f32 {
    (watts.max(0.0) / impedance_ohm.max(1.0)).sqrt()
}

pub fn adat_capacity(sample_rate: u32, fiber_count: u32) -> AdatBudget {
    let smux_active = sample_rate > 48_000;
    let channels_per_fiber = if smux_active { 4 } else { 8 };
    AdatBudget {
        channels_per_fiber,
        total_channels: channels_per_fiber * fiber_count,
        smux_active,
    }
}

pub fn room_axial_modes(length_m: f32, width_m: f32, height_m: f32) -> RoomModes {
    let l = length_m.max(1.0);
    let w = width_m.max(1.0);
    let h = height_m.max(1.0);
    let volume_m3 = l * w * h;
    let surface_m2 = 2.0 * (l * w + l * h + w * h);
    let rt60_est_s = (0.161 * volume_m3 / (surface_m2 * 0.24)).clamp(0.25, 4.0);
    let schroeder_hz = 2000.0 * (rt60_est_s / volume_m3).sqrt();
    RoomModes {
        volume_m3,
        length_mode1_hz: SPEED_OF_SOUND_M_S / (2.0 * l),
        width_mode1_hz: SPEED_OF_SOUND_M_S / (2.0 * w),
        height_mode1_hz: SPEED_OF_SOUND_M_S / (2.0 * h),
        rt60_est_s,
        schroeder_hz,
    }
}
