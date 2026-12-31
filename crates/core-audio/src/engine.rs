use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering},
    mpsc::{self, Sender},
    Arc, Mutex,
};
use std::thread;

use core_dsp::{
    dynamics::{LimiterMode, TruePeakMasterLimiter},
    generator::{
        ChannelRoute, ChordSynth, DroneSynth, MetronomeEngine, SignalGenerator, SignalKind,
        Subdivision, TimeSignature, VocalisePlayer,
    },
    lin_to_db,
    looper::ABLooper,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, RingBuffer};
use serde::{Deserialize, Serialize};

pub const ANALYSIS_BUF_LEN: usize = 8192;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AudioTelemetry {
    pub output_running: bool,
    pub input_running: bool,
    pub sample_rate: u32,
    pub input_sample_rate: u32,
    pub peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub current_beat: u8,
    pub metro_bar: u32,
    pub metro_bpm_live: f32,
    pub metro_gap_muted: bool,
    pub stems_pos_frac: f32,
    pub stems_playing: bool,
    pub looper_pos_frac: f32,
    pub looper_playing: bool,
    pub vocalise_active: bool,
    pub vocalise_freq_hz: f32,
    pub vocalise_progress: f32,
    pub seq_playing: bool,
    pub blocks: u64,
}

/// Compact 16-bit PCM stem storage (96 dB SNR, ~4× smaller RAM footprint than stereo f32).
pub struct StemBuffers {
    pub sample_rate: u32,
    pub vocal: Vec<i16>,
    pub bass: Vec<i16>,
    pub drums: Vec<i16>,
    pub other_l: Vec<i16>,
    pub other_r: Vec<i16>,
}

impl StemBuffers {
    pub fn from_f32_stems(
        sample_rate: u32,
        vocal_l: &[f32],
        bass_l: &[f32],
        drums_l: &[f32],
        other_l: &[f32],
        other_r: &[f32],
    ) -> Self {
        let to_i16 = |x: &f32| (x.clamp(-1.0, 1.0) * 32_767.0) as i16;
        Self {
            sample_rate,
            vocal: vocal_l.iter().map(to_i16).collect(),
            bass: bass_l.iter().map(to_i16).collect(),
            drums: drums_l.iter().map(to_i16).collect(),
            other_l: other_l.iter().map(to_i16).collect(),
            other_r: other_r.iter().map(to_i16).collect(),
        }
    }
}

pub enum AudioCommand {
    SetGenerator {
        active: bool,
        kind: SignalKind,
        freq_hz: f32,
        level_dbfs: f32,
        route: ChannelRoute,
    },
    SetMetronome {
        active: bool,
        bpm: f32,
        sig: TimeSignature,
        subdiv: Subdivision,
    },
    SetMetronomeMeter {
        active: bool,
        bpm: f32,
        numerator: u8,
        denominator: u8,
        subdiv: Subdivision,
        swing_pct: f32,
        timbre: u8,
    },
    SetMetronomeAccents([u8; 16]),
    SetMetronomeTrainer {
        enabled: bool,
        step_bpm: f32,
        every_bars: u32,
        target_bpm: f32,
        gap_play_bars: u32,
        gap_mute_bars: u32,
    },
    SetDrone {
        active: bool,
        freq_hz: f32,
    },
    TriggerChord([f32; 6], usize),
    PlaySequence {
        steps: Vec<([f32; 6], usize)>,
        step_ms: u32,
        looping: bool,
    },
    StopSequence,
    StartVocalise {
        program: usize,
        low_midi: f32,
        high_midi: f32,
        tempo_bpm: f32,
        looping: bool,
        modulate: bool,
    },
    UpdateVocalise {
        program: usize,
        low_midi: f32,
        high_midi: f32,
        tempo_bpm: f32,
        looping: bool,
        modulate: bool,
    },
    StopVocalise,
    SetPhaseInvertRight(bool),
    SetMonoSum(bool),
    LoadLooper {
        left: Vec<f32>,
        right: Vec<f32>,
        sample_rate: u32,
    },
    SetLooper {
        playing: bool,
        a_frac: f32,
        b_frac: f32,
        speed: f32,
        semitones: i32,
    },
    LoadStems(Box<StemBuffers>),
    SetStemsPlayback {
        playing: bool,
        looping: bool,
        seek_frac: Option<f32>,
    },
    SetStemMix {
        idx: usize,
        gain: f32,
        solo: bool,
        mute: bool,
    },
    SetMonitorLoopback(bool),
    SetMute(bool),
}

pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host.default_output_device().and_then(|d| d.name().ok()).unwrap_or_default();
    let mut out = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for dev in devs {
            let name = dev.name().unwrap_or_else(|_| "Sortie audio".into());
            let cfg = dev.default_output_config().ok();
            out.push(AudioDeviceInfo {
                is_default: name == default_name,
                sample_rate: cfg.as_ref().map(|c| c.sample_rate().0).unwrap_or(48_000),
                channels: cfg.as_ref().map(|c| c.channels()).unwrap_or(2),
                name,
            });
        }
    }
    out
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok()).unwrap_or_default();
    let mut out = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for dev in devs {
            let name = dev.name().unwrap_or_else(|_| "Entrée audio".into());
            let cfg = dev.default_input_config().ok();
            out.push(AudioDeviceInfo {
                is_default: name == default_name,
                sample_rate: cfg.as_ref().map(|c| c.sample_rate().0).unwrap_or(48_000),
                channels: cfg.as_ref().map(|c| c.channels()).unwrap_or(1),
                name,
            });
        }
    }
    out
}

struct StemPlayer {
    stems: Option<Box<StemBuffers>>,
    output_sr: f64,
    pos_f: f64,
    playing: bool,
    looping: bool,
    gains: [f32; 4],
    solos: [bool; 4],
    mutes: [bool; 4],
}

impl StemPlayer {
    fn new(output_sr: u32) -> Self {
        Self {
            stems: None,
            output_sr: output_sr.max(8_000) as f64,
            pos_f: 0.0,
            playing: false,
            looping: true,
            gains: [1.0, 0.76, 0.65, 0.50],
            solos: [false; 4],
            mutes: [false; 4],
        }
    }

    fn len(&self) -> usize {
        self.stems.as_ref().map(|s| s.vocal.len()).unwrap_or(0)
    }

    fn pos_frac(&self) -> f32 {
        let len = self.len();
        if len == 0 { 0.0 } else { (self.pos_f as f32 / len as f32).clamp(0.0, 1.0) }
    }

    #[inline]
    fn next_stereo(&mut self) -> (f32, f32) {
        if !self.playing { return (0.0, 0.0); }
        let s = match self.stems.as_ref() {
            Some(st) if !st.vocal.is_empty() => st,
            _ => return (0.0, 0.0),
        };
        let len = s.vocal.len();
        if self.pos_f >= len as f64 {
            if self.looping {
                self.pos_f %= len as f64;
            } else {
                self.playing = false;
                return (0.0, 0.0);
            }
        }
        let p = (self.pos_f.floor() as usize).min(len - 1);
        let ratio = s.sample_rate.max(8_000) as f64 / self.output_sr;
        self.pos_f += ratio;

        let any_solo = self.solos.iter().any(|&v| v);
        let active = |i: usize| -> bool {
            if self.mutes[i] { false } else if any_solo { self.solos[i] } else { true }
        };

        const INV: f32 = 1.0 / 32_767.0;
        let mut l = 0.0_f32;
        let mut r = 0.0_f32;
        if active(0) { let v = s.vocal[p] as f32 * INV * self.gains[0]; l += v; r += v; }
        if active(1) { let v = s.bass[p] as f32 * INV * self.gains[1]; l += v; r += v; }
        if active(2) { let v = s.drums[p] as f32 * INV * self.gains[2]; l += v; r += v; }
        if active(3) {
            l += s.other_l[p] as f32 * INV * self.gains[3];
            r += s.other_r[p] as f32 * INV * self.gains[3];
        }
        (l, r)
    }
}

/// UI-side lock-free consumer draining stereo `(l, r)` frames from a CPAL callback ring buffer.
struct AnalysisDrainer {
    cons: Consumer<(f32, f32)>,
    hist_l: Vec<f32>,
    hist_r: Vec<f32>,
    pos: usize,
}

impl AnalysisDrainer {
    fn new(cons: Consumer<(f32, f32)>) -> Self {
        Self {
            cons,
            hist_l: vec![0.0; ANALYSIS_BUF_LEN],
            hist_r: vec![0.0; ANALYSIS_BUF_LEN],
            pos: 0,
        }
    }

    fn drain_and_copy(&mut self, out_l: &mut Vec<f32>, out_r: &mut Vec<f32>, frames: usize) -> usize {
        let mut new_cnt = 0usize;
        while let Ok((l, r)) = self.cons.pop() {
            self.hist_l[self.pos] = l;
            self.hist_r[self.pos] = r;
            self.pos = (self.pos + 1) & (ANALYSIS_BUF_LEN - 1);
            new_cnt += 1;
        }
        let count = frames.min(ANALYSIS_BUF_LEN);
        out_l.clear();
        out_r.clear();
        out_l.reserve(count);
        out_r.reserve(count);
        let start = (self.pos + ANALYSIS_BUF_LEN - count) & (ANALYSIS_BUF_LEN - 1);
        for i in 0..count {
            let idx = (start + i) & (ANALYSIS_BUF_LEN - 1);
            out_l.push(self.hist_l[idx]);
            out_r.push(self.hist_r[idx]);
        }
        new_cnt
    }
}

pub struct AudioEngineHandle {
    tx: Sender<AudioCommand>,
    stop_flag: Arc<AtomicBool>,
    sample_rate: u32,
    input_sample_rate: Arc<AtomicU32>,
    input_running: Arc<AtomicBool>,
    output_running: Arc<AtomicBool>,
    monitor_loopback: Arc<AtomicBool>,
    peak_bits: Arc<AtomicU32>,
    rms_bits: Arc<AtomicU32>,
    beat: Arc<AtomicU8>,
    metro_bar: Arc<AtomicU32>,
    metro_bpm_bits: Arc<AtomicU32>,
    metro_gap_muted: Arc<AtomicBool>,
    stems_pos_bits: Arc<AtomicU32>,
    stems_playing: Arc<AtomicBool>,
    looper_pos_bits: Arc<AtomicU32>,
    looper_playing: Arc<AtomicBool>,
    vocalise_active: Arc<AtomicBool>,
    vocalise_freq_bits: Arc<AtomicU32>,
    vocalise_prog_bits: Arc<AtomicU32>,
    seq_playing: Arc<AtomicBool>,
    blocks: Arc<AtomicU64>,
    input_drainer: Mutex<AnalysisDrainer>,
    loopback_drainer: Mutex<AnalysisDrainer>,
    pub output_device_name: String,
    pub input_device_name: String,
}

impl Drop for AudioEngineHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl AudioEngineHandle {
    pub fn start_default() -> Result<Self, String> {
        Self::start_with_devices(None, None)
    }

    pub fn start_with_devices(output_name: Option<&str>, input_name: Option<&str>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(u32, String), String>>(1);

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_out = stop_flag.clone();
        let stop_in = stop_flag.clone();

        let peak_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let rms_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let beat = Arc::new(AtomicU8::new(0));
        let metro_bar = Arc::new(AtomicU32::new(1));
        let metro_bpm_bits = Arc::new(AtomicU32::new(96.0_f32.to_bits()));
        let metro_gap_muted = Arc::new(AtomicBool::new(false));
        let stems_pos_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let stems_playing = Arc::new(AtomicBool::new(false));
        let looper_pos_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let looper_playing = Arc::new(AtomicBool::new(false));
        let vocalise_active = Arc::new(AtomicBool::new(false));
        let vocalise_freq_bits = Arc::new(AtomicU32::new(220.0_f32.to_bits()));
        let vocalise_prog_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let seq_playing = Arc::new(AtomicBool::new(false));
        let blocks = Arc::new(AtomicU64::new(0));
        let output_running = Arc::new(AtomicBool::new(false));
        let input_running = Arc::new(AtomicBool::new(false));
        let input_sample_rate = Arc::new(AtomicU32::new(48_000));
        let monitor_loopback = Arc::new(AtomicBool::new(true));

        let (mut lb_prod, lb_cons) = RingBuffer::<(f32, f32)>::new(16_384);
        let (mut in_prod, in_cons) = RingBuffer::<(f32, f32)>::new(16_384);

        let pk_cb = peak_bits.clone();
        let rms_cb = rms_bits.clone();
        let beat_cb = beat.clone();
        let mbar_cb = metro_bar.clone();
        let mbpm_cb = metro_bpm_bits.clone();
        let mgap_cb = metro_gap_muted.clone();
        let sp_cb = stems_pos_bits.clone();
        let spl_cb = stems_playing.clone();
        let lp_cb = looper_pos_bits.clone();
        let lpl_cb = looper_playing.clone();
        let va_cb = vocalise_active.clone();
        let vf_cb = vocalise_freq_bits.clone();
        let vp_cb = vocalise_prog_bits.clone();
        let sq_cb = seq_playing.clone();
        let blk_cb = blocks.clone();
        let out_run_cb = output_running.clone();
        let out_name_req = output_name.map(|s| s.to_string());

        thread::spawn(move || {
            let host = cpal::default_host();
            let device = out_name_req
                .as_deref()
                .and_then(|target| {
                    host.output_devices()
                        .ok()
                        .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(target)))
                })
                .or_else(|| host.default_output_device());
            let device = match device {
                Some(d) => d,
                None => { let _ = ready_tx.send(Err("Aucune sortie audio détectée".into())); return; }
            };
            let dev_name = device.name().unwrap_or_else(|_| "Sortie standard".into());
            let supported = match device.default_output_config() {
                Ok(c) => c,
                Err(e) => { let _ = ready_tx.send(Err(format!("Config sortie invalide : {e}"))); return; }
            };
            let sr = supported.sample_rate().0;
            let channels = supported.channels() as usize;
            let config: cpal::StreamConfig = supported.into();

            let (mut prod, mut cons) = RingBuffer::<AudioCommand>::new(512);
            let mut gen = SignalGenerator::new(sr as f32);
            let mut gen_on = false;
            let mut gen_invert_r = false;
            let mut met = MetronomeEngine::new(sr as f32);
            let mut drone = DroneSynth::new(sr as f32);
            let mut chord = ChordSynth::new(sr as f32);
            let mut vocalise = VocalisePlayer::new(sr as f32);
            let mut looper = ABLooper::new(sr as f32);
            let mut stems = StemPlayer::new(sr);
            let mut lim = TruePeakMasterLimiter::new(sr as f32, LimiterMode::Live, -1.0, 30.0, true);
            let mut muted = false;
            let mut bus_invert_r = false;
            let mut mono_sum = false;

            let stream = device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    while let Ok(cmd) = cons.pop() {
                        match cmd {
                            AudioCommand::SetGenerator { active, kind, freq_hz, level_dbfs, route } => {
                                gen_on = active;
                                gen_invert_r = route == ChannelRoute::InvertRight;
                                gen.set_route(route);
                                gen.configure(kind, freq_hz, level_dbfs);
                            }
                            AudioCommand::SetMetronome { active, bpm, sig, subdiv } => {
                                met.configure_full(active, bpm, sig, subdiv);
                            }
                            AudioCommand::SetMetronomeMeter { active, bpm, numerator, denominator, subdiv, swing_pct, timbre } => {
                                met.configure_meter(active, bpm, numerator, denominator, subdiv, swing_pct, timbre);
                            }
                            AudioCommand::SetMetronomeAccents(accents) => met.set_beat_accents(accents),
                            AudioCommand::SetMetronomeTrainer { enabled, step_bpm, every_bars, target_bpm, gap_play_bars, gap_mute_bars } => {
                                met.set_trainer(enabled, step_bpm, every_bars, target_bpm, gap_play_bars, gap_mute_bars);
                            }
                            AudioCommand::SetDrone { active, freq_hz } => drone.configure(active, freq_hz),
                            AudioCommand::TriggerChord(freqs, n) => chord.trigger(&freqs[..n.min(6)]),
                            AudioCommand::PlaySequence { steps, step_ms, looping } => chord.start_sequence(steps, step_ms, looping),
                            AudioCommand::StopSequence => chord.stop_sequence(),
                            AudioCommand::StartVocalise { program, low_midi, high_midi, tempo_bpm, looping, modulate } => {
                                vocalise.start_full(program, low_midi, high_midi, tempo_bpm, looping, modulate);
                            }
                            AudioCommand::UpdateVocalise { program, low_midi, high_midi, tempo_bpm, looping, modulate } => {
                                vocalise.update_options(program, low_midi, high_midi, tempo_bpm, looping, modulate);
                            }
                            AudioCommand::StopVocalise => vocalise.stop(),
                            AudioCommand::SetPhaseInvertRight(inv) => bus_invert_r = inv,
                            AudioCommand::SetMonoSum(m) => mono_sum = m,
                            AudioCommand::LoadLooper { left, right, sample_rate } => {
                                looper.load_stereo(left, right, sample_rate as f32);
                            }
                            AudioCommand::SetLooper { playing, a_frac, b_frac, speed, semitones } => {
                                looper.set_loop_frac(a_frac, b_frac);
                                looper.set_speed(speed);
                                looper.set_semitones(semitones);
                                looper.set_playing(playing);
                            }
                            AudioCommand::LoadStems(sb) => {
                                stems.stems = Some(sb);
                                stems.pos_f = 0.0;
                            }
                            AudioCommand::SetStemsPlayback { playing, looping, seek_frac } => {
                                stems.playing = playing;
                                stems.looping = looping;
                                if let Some(frac) = seek_frac {
                                    stems.pos_f = (frac.clamp(0.0, 0.999) as f64) * stems.len() as f64;
                                }
                            }
                            AudioCommand::SetStemMix { idx, gain, solo, mute } => {
                                if idx < 4 {
                                    stems.gains[idx] = gain.clamp(0.0, 1.5);
                                    stems.solos[idx] = solo;
                                    stems.mutes[idx] = mute;
                                }
                            }
                            AudioCommand::SetMonitorLoopback(_) => {}
                            AudioCommand::SetMute(m) => muted = m,
                        }
                    }

                    let mut pk = 0.0_f32;
                    let mut sum_sq = 0.0_f32;
                    let mut frames = 0usize;

                    for frame in data.chunks_mut(channels.max(1)) {
                        let (l, r) = if muted {
                            (0.0, 0.0)
                        } else {
                            let (gl, gr) = if gen_on { gen.next_stereo() } else { (0.0, 0.0) };
                            let m = met.next_sample();
                            let d = drone.next_sample();
                            let c = chord.next_sample();
                            let v = vocalise.next_sample();
                            let (ll, lr) = looper.next_stereo();
                            let (sl, sr_s) = stems.next_stereo();
                            let mono = m + d + c + v;
                            let mut out_l = gl + mono + ll + sl;
                            let mut out_r = gr + mono + lr + sr_s;
                            // Avoid double-inverting R when generator route is already L / -R
                            if bus_invert_r && !(gen_on && gen_invert_r) {
                                out_r = -out_r;
                            }
                            if mono_sum {
                                let ms = 0.5 * (out_l + out_r);
                                out_l = ms;
                                out_r = ms;
                            }
                            lim.process_stereo(out_l, out_r)
                        };
                        let _ = lb_prod.push((l, r));
                        let a = l.abs().max(r.abs());
                        if a > pk { pk = a; }
                        sum_sq += 0.5 * (l * l + r * r);
                        frames += 1;
                        if frame.len() >= 2 {
                            frame[0] = l;
                            frame[1] = r;
                            for extra in frame.iter_mut().skip(2) { *extra = 0.0; }
                        } else if let Some(s0) = frame.first_mut() {
                            *s0 = 0.5 * (l + r);
                        }
                    }

                    let rms = if frames > 0 { (sum_sq / frames as f32).sqrt() } else { 0.0 };
                    pk_cb.store(pk.to_bits(), Ordering::Relaxed);
                    rms_cb.store(rms.to_bits(), Ordering::Relaxed);
                    beat_cb.store(met.current_beat() as u8, Ordering::Relaxed);
                    mbar_cb.store(met.current_bar(), Ordering::Relaxed);
                    mbpm_cb.store(met.current_bpm().to_bits(), Ordering::Relaxed);
                    mgap_cb.store(met.is_gap_muted(), Ordering::Relaxed);
                    sp_cb.store(stems.pos_frac().to_bits(), Ordering::Relaxed);
                    spl_cb.store(stems.playing, Ordering::Relaxed);
                    lp_cb.store(looper.playhead_frac().to_bits(), Ordering::Relaxed);
                    lpl_cb.store(looper.is_playing(), Ordering::Relaxed);
                    va_cb.store(vocalise.is_active(), Ordering::Relaxed);
                    vf_cb.store(vocalise.current_freq_hz().to_bits(), Ordering::Relaxed);
                    vp_cb.store(vocalise.progress_frac().to_bits(), Ordering::Relaxed);
                    sq_cb.store(chord.is_sequence_playing(), Ordering::Relaxed);
                    blk_cb.fetch_add(1, Ordering::Relaxed);
                },
                |err| eprintln!("Erreur flux sortie audio : {err}"),
                None,
            );

            match stream {
                Ok(st) => {
                    if let Err(e) = st.play() {
                        let _ = ready_tx.send(Err(format!("Échec lecture flux : {e}")));
                        return;
                    }
                    out_run_cb.store(true, Ordering::Relaxed);
                    let _ = ready_tx.send(Ok((sr, dev_name)));
                    while !stop_out.load(Ordering::Relaxed) {
                        match rx.recv_timeout(std::time::Duration::from_millis(80)) {
                            Ok(cmd) => {
                                let _ = prod.push(cmd);
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    out_run_cb.store(false, Ordering::Relaxed);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Échec ouverture sortie : {e}")));
                }
            }
        });

        let (sample_rate, output_device_name) = ready_rx
            .recv()
            .map_err(|_| "Thread audio interrompu".to_string())??;

        let in_run_bg = input_running.clone();
        let in_sr_bg = input_sample_rate.clone();
        let in_name_req = input_name.map(|s| s.to_string());
        let (in_name_tx, in_name_rx) = mpsc::sync_channel::<String>(1);
        thread::spawn(move || {
            let host = cpal::default_host();
            let device = in_name_req
                .as_deref()
                .and_then(|target| {
                    host.input_devices()
                        .ok()
                        .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(target)))
                })
                .or_else(|| host.default_input_device());
            let device = match device {
                Some(d) => d,
                None => { let _ = in_name_tx.send("Aucune entrée".into()); return; }
            };
            let name = device.name().unwrap_or_else(|_| "Entrée 1".into());
            let supported = match device.default_input_config() {
                Ok(c) => c,
                Err(_) => { let _ = in_name_tx.send("Entrée indisponible".into()); return; }
            };
            let isr = supported.sample_rate().0;
            let channels = supported.channels() as usize;
            let cfg: cpal::StreamConfig = supported.into();
            let stream = device.build_input_stream(
                &cfg,
                move |data: &[f32], _| {
                    for frame in data.chunks(channels.max(1)) {
                        let l = frame[0];
                        let r = if frame.len() >= 2 { frame[1] } else { l };
                        let _ = in_prod.push((l, r));
                    }
                },
                |_err| {},
                None,
            );
            match stream {
                Ok(st) if st.play().is_ok() => {
                    in_sr_bg.store(isr, Ordering::Relaxed);
                    in_run_bg.store(true, Ordering::Relaxed);
                    let _ = in_name_tx.send(name);
                    while !stop_in.load(Ordering::Relaxed) {
                        thread::sleep(std::time::Duration::from_millis(120));
                    }
                    in_run_bg.store(false, Ordering::Relaxed);
                }
                _ => {
                    let _ = in_name_tx.send("Entrée inactive".into());
                }
            }
        });
        let input_device_name = in_name_rx
            .recv_timeout(std::time::Duration::from_millis(600))
            .unwrap_or_else(|_| "Entrée 1".into());

        Ok(Self {
            tx,
            stop_flag,
            sample_rate,
            input_sample_rate,
            input_running,
            output_running,
            monitor_loopback,
            peak_bits,
            rms_bits,
            beat,
            metro_bar,
            metro_bpm_bits,
            metro_gap_muted,
            stems_pos_bits,
            stems_playing,
            looper_pos_bits,
            looper_playing,
            vocalise_active,
            vocalise_freq_bits,
            vocalise_prog_bits,
            seq_playing,
            blocks,
            input_drainer: Mutex::new(AnalysisDrainer::new(in_cons)),
            loopback_drainer: Mutex::new(AnalysisDrainer::new(lb_cons)),
            output_device_name,
            input_device_name,
        })
    }

    pub fn send(&self, cmd: AudioCommand) {
        if let AudioCommand::SetMonitorLoopback(lb) = cmd {
            self.monitor_loopback.store(lb, Ordering::Relaxed);
        }
        let _ = self.tx.send(cmd);
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn input_sample_rate(&self) -> u32 {
        self.input_sample_rate.load(Ordering::Relaxed)
    }

    pub fn active_analysis_sample_rate(&self) -> u32 {
        let use_lb = self.monitor_loopback.load(Ordering::Relaxed) || !self.input_running.load(Ordering::Relaxed);
        if use_lb { self.sample_rate } else { self.input_sample_rate.load(Ordering::Relaxed) }
    }

    pub fn is_loopback(&self) -> bool {
        self.monitor_loopback.load(Ordering::Relaxed)
    }

    /// Drains lock-free ring buffers and copies the latest `frames` stereo samples.
    /// Returns the exact count of newly arrived frames since the last call (zero duplicate FFT feeding).
    pub fn drain_analysis_frames(&self, out_l: &mut Vec<f32>, out_r: &mut Vec<f32>, frames: usize) -> usize {
        let use_lb = self.monitor_loopback.load(Ordering::Relaxed) || !self.input_running.load(Ordering::Relaxed);
        // Drain inactive buffer lightly so it never stays stale when switching source
        if let Ok(mut d) = if use_lb { self.input_drainer.lock() } else { self.loopback_drainer.lock() } {
            while d.cons.pop().is_ok() {}
        }
        let src = if use_lb { &self.loopback_drainer } else { &self.input_drainer };
        if let Ok(mut guard) = src.lock() {
            guard.drain_and_copy(out_l, out_r, frames)
        } else {
            0
        }
    }

    pub fn copy_analysis_frames(&self, out_l: &mut Vec<f32>, out_r: &mut Vec<f32>, frames: usize) {
        let _ = self.drain_analysis_frames(out_l, out_r, frames);
    }

    pub fn telemetry(&self) -> AudioTelemetry {
        let pk = f32::from_bits(self.peak_bits.load(Ordering::Relaxed));
        let rms = f32::from_bits(self.rms_bits.load(Ordering::Relaxed));
        AudioTelemetry {
            output_running: self.output_running.load(Ordering::Relaxed),
            input_running: self.input_running.load(Ordering::Relaxed),
            sample_rate: self.sample_rate,
            input_sample_rate: self.input_sample_rate.load(Ordering::Relaxed),
            peak_dbfs: lin_to_db(pk),
            rms_dbfs: lin_to_db(rms),
            current_beat: self.beat.load(Ordering::Relaxed),
            metro_bar: self.metro_bar.load(Ordering::Relaxed),
            metro_bpm_live: f32::from_bits(self.metro_bpm_bits.load(Ordering::Relaxed)),
            metro_gap_muted: self.metro_gap_muted.load(Ordering::Relaxed),
            stems_pos_frac: f32::from_bits(self.stems_pos_bits.load(Ordering::Relaxed)),
            stems_playing: self.stems_playing.load(Ordering::Relaxed),
            looper_pos_frac: f32::from_bits(self.looper_pos_bits.load(Ordering::Relaxed)),
            looper_playing: self.looper_playing.load(Ordering::Relaxed),
            vocalise_active: self.vocalise_active.load(Ordering::Relaxed),
            vocalise_freq_hz: f32::from_bits(self.vocalise_freq_bits.load(Ordering::Relaxed)),
            vocalise_progress: f32::from_bits(self.vocalise_prog_bits.load(Ordering::Relaxed)),
            seq_playing: self.seq_playing.load(Ordering::Relaxed),
            blocks: self.blocks.load(Ordering::Relaxed),
        }
    }
}
