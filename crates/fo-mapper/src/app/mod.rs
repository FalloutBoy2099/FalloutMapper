mod frame;
mod state;

use crate::edit_ui::EditState;
use crate::file_ui::FileUi;
use crate::loader::{LoadResult, LoadedMap};
use crate::prefs::Prefs;
use crate::scripts::ScriptsState;
use crate::selection::Selection;
use crate::view::Camera;
use crate::world_ui::WorldUi;
use eframe::egui::{self, Rect, TextureHandle};


use fo_core::{ArtLibrary, GameData, MapEntry, PaletteAnim};
use fo_scene::LayerSet;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

pub(crate) const KEY_GAME_DIR: &str = "game_dir";
pub(crate) const KEY_LAST_MAP: &str = "last_map";
pub(crate) const KEY_LAYERS: &str = "layers2";
pub(crate) const KEY_VIEW: &str = "view_flags";
pub(crate) const KEY_MAPLIST: &str = "maplist_mode";
pub(crate) const KEY_TOOLBAR: &str = "toolbar_tools";
pub(crate) const KEY_DOCK: &str = "dock_layout";
pub(crate) const KEY_AUDIO: &str = "audio_prefs";
pub(crate) const KEY_RECENT_GAMES: &str = "recent_games";
pub(crate) const KEY_RECENT_SAVE: &str = "recent_save_dirs";
/// Nombre maximal de textures créées par image affichée (évite un blocage au premier affichage).
pub(crate) const TEXTURE_BUDGET: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Map,
    Scripts,
    World,
}

pub(crate) struct Game {
    pub data: Arc<GameData>,
    pub art: Arc<ArtLibrary>,
    pub maps: Vec<MapEntry>,
}

/// Action en attente de la réponse à « enregistrer les modifications ? ».
#[derive(Clone)]
pub(crate) enum Confirm {
    Quit,
    Close,
}

pub(crate) struct PidExamples {
    pub pid: u32,
    /// `(nom_carte, occurrences, première_élévation, premier_hexagone)`
    pub hits: Vec<(String, usize, usize, u32)>,
}

pub struct MapperApp {
    pub(crate) game: Option<Game>,
    pub(crate) status: String,
    pub(crate) filter: String,
    pub(crate) loading: Option<String>,
    pub(crate) current: Option<LoadedMap>,
    pub(crate) elevation: usize,
    pub(crate) camera: Camera,
    pub(crate) needs_fit: bool,
    /// Vue de départ d'une carte qui vient de charger : 50 % de zoom, centrée sur le point de départ du joueur.
    pub(crate) start_view: bool,
    pub(crate) clip: Option<crate::extras::Clipboard>,
    /// Onglets de cartes : l'entrée `active_tab` est un simple emplacement (la carte active est dans les champs ci-dessus).
    pub(crate) docs: Vec<crate::tabs::Doc>,
    /// Fermeture groupée d'onglets en cours (« Fermer les autres » / « Fermer tous »).
    pub(crate) close_batch: Option<crate::tabs::CloseBatch>,
    /// Liste des cartes : à plat ou par dossiers, tri alphabétique ou dans l'ordre du jeu, croissant ou décroissant.
    /// Boutons d'outils de la barre du haut : ordre et visibilité (modifiables par clic droit sur la barre).
    pub(crate) toolbar_tools: Vec<(crate::edit_ui::Tool, bool)>,
    pub(crate) toolbar_dialog: bool,
    pub(crate) fill: crate::fill_ui::FillState,
    pub(crate) palette: crate::command_palette::PaletteState,
    pub(crate) map_list: crate::map_list_ui::MapListConfig,
    pub(crate) active_tab: usize,
    /// Onglet affiché à droite de la carte active (vue côte à côte).
    pub(crate) split: Option<usize>,
    pub(crate) analysis: crate::analysis_ui::AnalysisState,
    pub(crate) cross_drag: bool,
    pub(crate) history_open: bool,
    pub(crate) legend_open: bool,
    pub(crate) log: crate::log_ui::LogState,
    pub(crate) window: crate::window_state::WindowState,
    pub(crate) dialog: Option<crate::file_dialog::DialogState>,
    pub(crate) find: crate::find_ui::FindState,
    pub(crate) check: crate::check_ui::CheckState,
    pub(crate) diff: crate::diff_ui::DiffState,
    pub(crate) msg: crate::msg_ui::MsgEditor,
    pub(crate) preview: crate::preview::PreviewState,
    pub(crate) recovery: crate::recovery::RecoveryState,
    pub(crate) export: crate::export_ui::ExportState,
    pub(crate) frm_import: crate::frm_import_ui::FrmImportState,
    pub(crate) proto_editor: crate::proto_ui::ProtoEditorState,
    pub(crate) walk: crate::walk_ui::WalkState,
    pub(crate) library: crate::library_ui::LibraryState,
    pub(crate) minimap: crate::minimap::MinimapState,
    pub(crate) procgen: crate::procgen_ui::GenState,
    pub(crate) links: crate::links_ui::LinksState,
    pub(crate) recent_games: Vec<PathBuf>,
    pub(crate) recent_save_dirs: Vec<PathBuf>,
    pub(crate) profiles: crate::profiles::ProfileState,
    /// Action dont la touche attend d'être choisie dans les options.
    pub(crate) rebinding: Option<crate::prefs::KeyAction>,
    /// Onglet affiché dans la fenêtre Options.
    pub(crate) prefs_tab: usize,
    pub(crate) show_scripted: bool,
    pub(crate) show_left: bool,
    pub(crate) show_right: bool,
    pub(crate) dock: crate::dock::DockLayout,
    pub(crate) audio: crate::audio::AmbientAudio,
    pub(crate) pid_examples: Option<PidExamples>,
    pub(crate) layers: LayerSet,
    pub(crate) show_markers: bool,
    pub(crate) show_grid: bool,
    pub(crate) show_edges: bool,
    pub(crate) show_lights: bool,
    pub(crate) selection: Selection,
    pub(crate) hover_hex: Option<u32>,
    /// Zone du canevas de la carte à l'image précédente (pour poser un motif glissé depuis la bibliothèque).
    pub(crate) canvas_rect: Rect,
    pub(crate) textures: HashMap<u64, TextureHandle>,
    pub(crate) effects: crate::effects::EffectsCache,
    pub(crate) tx: Sender<LoadResult>,
    pub(crate) rx: Receiver<LoadResult>,
    pub(crate) fusion_tx: Sender<Result<String, String>>,
    pub(crate) fusion_rx: Receiver<Result<String, String>>,
    pub(crate) fusion_pending: bool,
    pub(crate) pending_map: Option<String>,
    pub(crate) mode: Mode,
    pub(crate) scripts: ScriptsState,
    pub(crate) edit: EditState,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) file: FileUi,
    pub(crate) prefs: Prefs,
    pub(crate) prefs_open: bool,
    /// Texte d'aide de l'élément survolé à l'image précédente (zone d'information du bas).
    pub(crate) hint: String,
    pub(crate) hint_next: String,
    /// Contexte egui conservé pour les essais automatiques.
    pub(crate) ctx_handle: Option<egui::Context>,
    pub(crate) world: WorldUi,
    pub(crate) title: String,
    /// Script à ouvrir dans l'onglet Scripts (demandé depuis un panneau d'édition).
    pub(crate) open_script_request: Option<String>,
    pub(crate) anim: PaletteAnim,
    pub(crate) anim_on: bool,
    pub(crate) anim_start: Instant,
    pub(crate) anim_keys: HashMap<u64, u64>,
    /// Décors à plusieurs images (FID, orientation) → (nombre d'images, images par seconde) ; `None` : une seule image.
    pub(crate) frame_info: HashMap<(u32, u32), Option<(usize, u16)>>,
    #[cfg(feature = "dev-tools")]
    pub(crate) selftest: Option<crate::selftest::SelfTest>,
}

impl MapperApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        game_dir: Option<PathBuf>,
        map: Option<String>,
        script: Option<String>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let (fusion_tx, fusion_rx) = mpsc::channel();
        let storage = cc.storage;
        // Les réglages vivent dans la base de registre ; à défaut (première ouverture après le changement), on lit l'ancien stockage.
        let saved = |k: &str| crate::settings::get(k).or_else(|| storage.and_then(|s| s.get_string(k)));
        let prefs = Prefs::load(|k| saved(k));
        let startup_game_dir = game_dir.clone().or_else(|| {
            saved(KEY_GAME_DIR)
                .filter(|_| prefs.open_last_game)
                .map(PathBuf::from)
        });
        let profiles = crate::profiles::ProfileState::load(|k| saved(k), startup_game_dir.clone());
        crate::i18n::set_lang(prefs.lang);
        cc.egui_ctx.set_theme(prefs.theme.preference());
        crate::ui_kit::apply_theme(&cc.egui_ctx);
        cc.egui_ctx.set_zoom_factor(prefs.ui_scale);
        // Réglages d'affichage mémorisés (ignorés pour les captures et auto-tests, qui partent toujours de l'état par défaut).
        let view = saved(KEY_VIEW)
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|_| {
                std::env::var_os("FO_SHOT").is_none() && std::env::var_os("FO_SELFTEST").is_none()
            });
        let flag = |bit: u16, default: bool| view.map_or(default, |v| v & (1 << bit) != 0);
        let layers = saved(KEY_LAYERS)
            .and_then(|s| s.parse::<u8>().ok())
            .map_or(LayerSet::all(), LayerSet::from_bits);
        let mut app = Self {
            game: None,
            status: crate::i18n::t("Choisissez le dossier de Fallout 2 (menu Fichier).").into(),
            filter: String::new(),
            loading: None,
            current: None,
            elevation: 0,
            camera: Camera::default(),
            needs_fit: true,
            start_view: false,
            clip: None,
            docs: Vec::new(),
            close_batch: None,
            toolbar_tools: saved(KEY_TOOLBAR).map_or_else(crate::toolbar::default_tools, |s| {
                crate::toolbar::tools_from_string(&s)
            }),
            toolbar_dialog: false,
            fill: Default::default(),
            palette: Default::default(),
            map_list: crate::map_list_ui::MapListConfig::from_saved(saved(KEY_MAPLIST).as_deref()),
            active_tab: 0,
            split: None,
            analysis: Default::default(),
            cross_drag: false,
            history_open: false,
            legend_open: false,
            log: Default::default(),
            window: crate::window_state::WindowState::load(),
            dialog: None,
            find: Default::default(),
            check: Default::default(),
            diff: Default::default(),
            msg: Default::default(),
            preview: Default::default(),
            recovery: Default::default(),
            export: Default::default(),
            frm_import: Default::default(),
            proto_editor: Default::default(),
            walk: {
                let mut w = crate::walk_ui::WalkState::default();
                w.on = flag(8, w.on);
                w
            },
            library: Default::default(),
            minimap: {
                let mut m = crate::minimap::MinimapState::new();
                m.on = flag(7, m.on);
                m
            },
            procgen: Default::default(),
            links: Default::default(),
            recent_games: saved(KEY_RECENT_GAMES)
                .map(|s| crate::file_dialog::recent_from_string(&s))
                .unwrap_or_default(),
            recent_save_dirs: saved(KEY_RECENT_SAVE)
                .map(|s| crate::file_dialog::recent_from_string(&s))
                .unwrap_or_default(),
            profiles,
            rebinding: None,
            prefs_tab: 0,
            show_scripted: flag(0, false),
            show_left: flag(1, true),
            show_right: flag(2, true),
            dock: saved(KEY_DOCK)
                .map(|s| crate::dock::DockLayout::from_json(&s))
                .unwrap_or_default(),
            audio: {
                let mut a = crate::audio::AmbientAudio::default();
                if let Some(s) = saved(KEY_AUDIO) {
                    a.prefs = crate::audio::AudioPrefs::from_json(&s);
                }
                a
            },
            pid_examples: None,
            layers,
            show_markers: flag(3, true),
            show_grid: flag(4, false),
            show_edges: flag(5, true),
            show_lights: flag(6, false),
            selection: Selection::default(),
            hover_hex: None,
            canvas_rect: Rect::NOTHING,
            textures: HashMap::new(),
            effects: crate::effects::EffectsCache::default(),
            tx,
            rx,
            fusion_tx,
            fusion_rx,
            fusion_pending: false,
            pending_map: map.or_else(|| saved(KEY_LAST_MAP).filter(|_| prefs.open_last_game)),
            mode: Mode::Map,
            scripts: ScriptsState::default(),
            edit: EditState::default(),
            confirm: None,
            file: FileUi::default(),
            prefs,
            prefs_open: false,
            hint: String::new(),
            hint_next: String::new(),
            ctx_handle: None,
            world: WorldUi::default(),
            title: String::new(),
            open_script_request: None,
            anim: PaletteAnim::default(),
            anim_on: true,
            anim_start: Instant::now(),
            anim_keys: HashMap::new(),
            frame_info: HashMap::new(),
            #[cfg(feature = "dev-tools")]
            selftest: crate::selftest::SelfTest::from_env(),
        };
        if let Some(dir) = game_dir {
            if let Some(index) = app.profiles.items.iter().position(|p| p.map_dir == dir) {
                app.profiles.active = index;
            } else {
                app.profiles.items.push(crate::profiles::GameProfile {
                    name: dir
                        .file_name()
                        .map_or_else(|| "Fallout".into(), |n| n.to_string_lossy().into_owned()),
                    map_dir: dir.clone(),
                    test_dir: PathBuf::new(),
                });
                app.profiles.active = app.profiles.items.len() - 1;
            }
            app.open_game(&dir, &cc.egui_ctx);
        } else if let Some(dir) = app
            .profiles
            .active()
            .map(|p| p.map_dir.clone())
            .or(startup_game_dir)
        {
            app.open_game(&dir, &cc.egui_ctx);
        }
        // Pratique pour les essais : FO_EDIT=1 démarre en mode édition, FO_TOOL choisit l'outil.
        #[cfg(feature = "dev-tools")]
        let selftest_active = app.selftest.is_some();
        #[cfg(not(feature = "dev-tools"))]
        let selftest_active = false;
        if std::env::var_os("FO_EDIT").is_some() || selftest_active {
            app.edit.enabled = true;
            app.edit.tool = match std::env::var("FO_TOOL").as_deref() {
                Ok("floor") => crate::edit_ui::Tool::Floor,
                Ok("roof") => crate::edit_ui::Tool::Roof,
                Ok("place") => crate::edit_ui::Tool::Place,
                Ok("spatial") => crate::edit_ui::Tool::Spatial,
                Ok("measure") => crate::edit_ui::Tool::Measure,
                _ => crate::edit_ui::Tool::Select,
            };
        }
        if let (Some(file), Some(g)) = (script, &app.game) {
            app.scripts.open_file(&g.data, &file);
            app.mode = Mode::Scripts;
        }
        app
    }
}
