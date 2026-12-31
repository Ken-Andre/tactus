#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use core_workers::{
    available_packs, cache_summary, count_win32_audio_devices, find_process_pids,
    focus_process_window, is_process_running, load_config, primary_work_area,
    query_system_memory, save_config, suite_memory_summary, windows_prefers_dark_mode, ThemeMode,
};
use slint::{Image, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

struct CatalogItem {
    id: &'static str,
    name: &'static str,
    version: &'static str,
    bin_name: &'static str,
    description: &'static str,
    installed: bool,
    icon_bytes: &'static [u8],
}

const CATALOG: [CatalogItem; 7] = [
    CatalogItem {
        id: "outils",
        name: "Outils",
        version: "0.1.0",
        bin_name: "tactus-outils.exe",
        description: "Voix, séparation hors ligne, pratique et mesure",
        installed: true,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_outils.svg"),
    },
    CatalogItem {
        id: "console",
        name: "Console",
        version: "0.1.0",
        bin_name: "tactus-console.exe",
        description: "Mixage numérique N×N, 6 bandes EQ, scènes",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_console.svg"),
    },
    CatalogItem {
        id: "studio",
        name: "Studio",
        version: "0.1.0",
        bin_name: "tactus-studio.exe",
        description: "DAW production, piano-roll et multipiste RF64",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_studio.svg"),
    },
    CatalogItem {
        id: "rhythm",
        name: "Rhythm",
        version: "0.1.0",
        bin_name: "tactus-rhythm.exe",
        description: "Arrangeur multi-pistes et kits SFZ expressifs",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_rhythm.svg"),
    },
    CatalogItem {
        id: "academy",
        name: "Academy",
        version: "0.1.0",
        bin_name: "tactus-academy.exe",
        description: "Cursus acoustique, mixage et harmonie",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_academy.svg"),
    },
    CatalogItem {
        id: "earlab",
        name: "EarLab",
        version: "0.1.0",
        bin_name: "tactus-earlab.exe",
        description: "Entraînement auditif musical et ingénieur",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_earlab.svg"),
    },
    CatalogItem {
        id: "salle",
        name: "Salle",
        version: "0.1.0",
        bin_name: "tactus-salle.exe",
        description: "Simulation acoustique et calibration Farina",
        installed: false,
        icon_bytes: include_bytes!("../../../assets-bundled/icons/app_salle.svg"),
    },
];

fn sibling_binary(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let cand = exe.parent()?.join(name);
    if cand.exists() {
        Some(cand)
    } else {
        None
    }
}

fn file_size_mb_label(bin_name: &str) -> String {
    if let Some(p) = sibling_binary(bin_name) {
        if let Ok(m) = p.metadata() {
            let mb = m.len() as f32 / (1024.0 * 1024.0);
            return format!("{mb:.1} Mo").replace('.', ",");
        }
    }
    "—".into()
}

fn build_models(filter: &str) -> (ModelRc<AppRowData>, ModelRc<AppRowData>, usize) {
    let q = filter.trim().to_lowercase();
    let mut inst = Vec::new();
    let mut avail = Vec::new();
    let mut running_count = 0usize;

    for item in &CATALOG {
        if !q.is_empty()
            && !item.name.to_lowercase().contains(&q)
            && !item.description.to_lowercase().contains(&q)
        {
            continue;
        }
        let running = if item.installed {
            let r = is_process_running(item.bin_name);
            if r {
                running_count += 1;
            }
            r
        } else {
            false
        };
        let icon = Image::load_from_svg_data(item.icon_bytes).unwrap_or_default();
        let meta = if item.id == "outils" {
            format!("{} · {} · Voix, séparation, pratique", item.version, file_size_mb_label(item.bin_name))
        } else {
            format!("{} · {}", item.version, file_size_mb_label(item.bin_name))
        };
        let row = AppRowData {
            id: item.id.into(),
            name: item.name.into(),
            meta: meta.into(),
            description: item.description.into(),
            installed: item.installed,
            running,
            has_update: false,
            icon,
        };
        if item.installed {
            inst.push(row);
        } else {
            avail.push(row);
        }
    }

    (
        ModelRc::from(Rc::new(VecModel::from(inst))),
        ModelRc::from(Rc::new(VecModel::from(avail))),
        running_count,
    )
}

fn refresh_state(win: &ToolboxWindow, filter: &str) {
    let (inst, avail, _) = build_models(filter);
    win.set_installed_apps(inst);
    win.set_available_apps(avail);
    let app_exes: Vec<&str> = CATALOG.iter().map(|c| c.bin_name).collect();
    let (running_count, total_ws_mb) = suite_memory_summary(&app_exes);
    let footer = if running_count == 0 {
        format!("0 application ouverte · {total_ws_mb:.0} Mo Toolbox")
    } else if running_count == 1 {
        format!("1 application ouverte · {total_ws_mb:.0} Mo utilisés")
    } else {
        format!("{running_count} applications ouvertes · {total_ws_mb:.0} Mo utilisés")
    };
    win.set_footer_text(footer.into());
    let sys = query_system_memory();
    let (in_devs, out_devs) = count_win32_audio_devices();
    let cs = cache_summary();
    let cache_lbl = if cs.total_bytes < 1024 * 1024 {
        format!("{} Ko", (cs.total_bytes + 1023) / 1024)
    } else {
        format!("{:.1} Mo", cs.total_mb).replace('.', ",")
    };
    win.set_sys_mem_text(
        format!(
            "RAM libre : {} / {} Mo · Audio : {} E / {} S · Cache : {} · ONNX : {}",
            sys.available_mb,
            sys.total_mb,
            in_devs,
            out_devs,
            cache_lbl,
            if sys.onnx_worker_allowed {
                "autorisé"
            } else {
                "en garde (< 1 200 Mo)"
            }
        )
        .into(),
    );
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = load_config();
    if let Some(pos) = args.iter().position(|a| a == "--theme") {
        if let Some(val) = args.get(pos + 1) {
            cfg.theme = match val.as_str() {
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                _ => ThemeMode::Auto,
            };
        }
    }

    let win = ToolboxWindow::new()?;
    let theme_choice = match cfg.theme {
        ThemeMode::Light => 0,
        ThemeMode::Auto => 1,
        ThemeMode::Dark => 2,
    };
    let is_dark = match cfg.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => windows_prefers_dark_mode(),
    };
    win.set_theme_choice(theme_choice);
    win.set_dark_mode(is_dark);
    win.set_reduced_motion(cfg.reduced_motion);
    win.set_show_onboarding(cfg.show_onboarding);
    if args.iter().any(|a| a == "--settings") {
        win.set_show_settings(true);
    }

    let pack_rows: Vec<PackRowData> = available_packs()
        .into_iter()
        .map(|p| PackRowData {
            id: p.id.into(),
            name: p.name.into(),
            summary: p.summary.into(),
            size_label: p.size_label.into(),
            status_label: p.status_label.into(),
            installed: p.installed,
        })
        .collect();
    win.set_packs(ModelRc::from(Rc::new(VecModel::from(pack_rows))));

    refresh_state(&win, "");

    let w_launch = win.as_weak();
    win.on_launch_app(move |id| {
        if let Some(w) = w_launch.upgrade() {
            if let Some(item) = CATALOG.iter().find(|c| c.id == id.as_str()) {
                let existing = find_process_pids(item.bin_name);
                if let Some(&pid) = existing.first() {
                    if focus_process_window(pid) {
                        w.set_status_banner(
                            format!("{} déjà ouvert — fenêtre mise au premier plan.", item.name)
                                .into(),
                        );
                    } else {
                        w.set_status_banner(
                            format!("{} est déjà en cours d'exécution (PID {pid}).", item.name)
                                .into(),
                        );
                    }
                    return;
                }
                if let Some(path) = sibling_binary(item.bin_name) {
                    match Command::new(path).spawn() {
                        Ok(_) => w.set_status_banner(format!("{} lancé.", item.name).into()),
                        Err(e) => w.set_status_banner(format!("Erreur lancement : {e}").into()),
                    }
                } else {
                    w.set_status_banner(format!("{} introuvable dans le dossier.", item.bin_name).into());
                }
            }
        }
    });

    let w_qp = win.as_weak();
    win.on_launch_outils_page(move |page| {
        if let Some(w) = w_qp.upgrade() {
            let existing = find_process_pids("tactus-outils.exe");
            if let Some(&pid) = existing.first() {
                let _ = focus_process_window(pid);
                w.set_status_banner("Outils déjà ouvert — fenêtre mise au premier plan.".into());
                return;
            }
            if let Some(path) = sibling_binary("tactus-outils.exe") {
                match Command::new(path).args(["--page", page.as_str()]).spawn() {
                    Ok(_) => w.set_status_banner(format!("Outils ouvert sur {page}.").into()),
                    Err(e) => w.set_status_banner(format!("Erreur lancement : {e}").into()),
                }
            } else {
                w.set_status_banner("tactus-outils.exe introuvable dans le dossier.".into());
            }
        }
    });

    let w_inst = win.as_weak();
    win.on_install_app(move |id| {
        if let Some(w) = w_inst.upgrade() {
            if let Some(item) = CATALOG.iter().find(|c| c.id == id.as_str()) {
                w.set_status_banner(
                    format!(
                        "{} : spec prête (apps/{}/SPEC.md) — jalon suivant après Outils 0.1.0.",
                        item.name, item.id
                    )
                    .into(),
                );
            }
        }
    });

    let w_kb = win.as_weak();
    win.on_kebab_action(move |id, action| {
        if let Some(w) = w_kb.upgrade() {
            match action.as_str() {
                "open" => w.invoke_launch_app(id),
                "settings" => w.set_show_settings(true),
                "notes" => w.set_status_banner("Outils 0.1.0 : Voix, Séparation DSP, Pratique, Trousse.".into()),
                "logs" => {
                    let dir = core_workers::cache_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = Command::new("explorer.exe").arg(&dir).spawn();
                    }
                    w.set_status_banner(format!("Dossier ouvert : {}", dir.display()).into());
                }
                "uninstall" => {
                    w.set_status_banner("Outils 0.1.0 est le module pilote actif (désinstallation désactivée).".into());
                }
                _ => {}
            }
        }
    });

    let w_theme = win.as_weak();
    win.on_set_theme_choice(move |idx| {
        if let Some(w) = w_theme.upgrade() {
            w.set_theme_choice(idx);
            let mode = match idx {
                2 => ThemeMode::Dark,
                1 => ThemeMode::Auto,
                _ => ThemeMode::Light,
            };
            let dark = match mode {
                ThemeMode::Dark => true,
                ThemeMode::Light => false,
                ThemeMode::Auto => windows_prefers_dark_mode(),
            };
            w.set_dark_mode(dark);
            let mut c = load_config();
            c.theme = mode;
            let _ = save_config(&c);
        }
    });

    let w_rm = win.as_weak();
    win.on_toggle_reduced_motion(move || {
        if let Some(w) = w_rm.upgrade() {
            let next = !w.get_reduced_motion();
            w.set_reduced_motion(next);
            let mut c = load_config();
            c.reduced_motion = next;
            let _ = save_config(&c);
        }
    });

    let w_tob = win.as_weak();
    win.on_toggle_onboarding(move || {
        if let Some(w) = w_tob.upgrade() {
            let next = !w.get_show_onboarding();
            w.set_show_onboarding(next);
            let mut c = load_config();
            c.show_onboarding = next;
            let _ = save_config(&c);
        }
    });

    let w_ob = win.as_weak();
    win.on_dismiss_onboarding(move || {
        if let Some(w) = w_ob.upgrade() {
            w.set_show_onboarding(false);
            let mut c = load_config();
            c.show_onboarding = false;
            let _ = save_config(&c);
        }
    });

    let w_flt = win.as_weak();
    win.on_filter_changed(move |q| {
        if let Some(w) = w_flt.upgrade() {
            refresh_state(&w, q.as_str());
        }
    });

    let timer = Timer::default();
    let w_tm = win.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(w) = w_tm.upgrade() {
            let q = w.get_search_query();
            refresh_state(&w, q.as_str());
        }
    });

    win.show()?;
    let w_pos = win.as_weak();
    Timer::single_shot(Duration::from_millis(45), move || {
        if let Some(w) = w_pos.upgrade() {
            if let Some((wl, wt, ww, wh)) = primary_work_area() {
                let scale = w.window().scale_factor().max(1.0);
                let sz = w.window().size();
                let win_w = (sz.width as i32).max((456.0 * scale).round() as i32);
                let win_h = (sz.height as i32).max((678.0 * scale).round() as i32);
                let x = wl + ((ww - win_w) / 2).max(16);
                let y = wt + ((wh - win_h) / 2).max(16);
                w.window().set_position(slint::PhysicalPosition::new(x, y));
            }
        }
    });
    slint::run_event_loop()?;
    win.hide()
}
