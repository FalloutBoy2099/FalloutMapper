//! Palette de commandes (Ctrl+P) : une fenêtre avec un champ de recherche et la liste des actions de l'application (menus, outils, bascules
//! d'affichage), filtrée au fil de la frappe. Flèches pour choisir, Entrée pour lancer, Échap pour fermer.

use crate::app::{MapperApp, Mode};
use crate::edit_ui::Tool;
use crate::i18n::t;
use crate::prefs::KeyAction;
use eframe::egui;

#[derive(Default)]
pub(crate) struct PaletteState {
    pub open: bool,
    query: String,
    selected: usize,
}

impl PaletteState {
    /// Remet le champ de recherche à zéro à chaque ouverture.
    pub(crate) fn reset(&mut self) {
        self.query.clear();
        self.selected = 0;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cmd {
    OpenGame,
    NewMap,
    Thumbnails,
    CloseMap,
    Save,
    SaveAs,
    ExportImage,
    Play,
    Options,
    Quit,
    GenerateMap,
    EditMode,
    Undo,
    Redo,
    History,
    Find,
    Library,
    Check,
    Analyze,
    Msg,
    MapsTxt,
    WorldMap,
    Links,
    Markers,
    Minimap,
    Grid,
    Edges,
    Lights,
    Walk,
    Preview,
    AnimatePalette,
    Scripted,
    Legend,
    Fit,
    Log,
    LeftPanel,
    RightPanel,
    LockSelection,
    CustomizeToolbar,
    ToolTool(Tool),
}

struct Entry {
    label: String,
    shortcut: Option<String>,
    cmd: Cmd,
}

impl MapperApp {
    /// Les commandes utilisables maintenant (celles qui demandent une carte ouverte n'apparaissent pas sans elle).
    fn palette_entries(&self) -> Vec<Entry> {
        let game = self.game.is_some();
        let map = self.current.is_some() && self.mode == Mode::Map;
        let sc = |a: KeyAction| Some(self.prefs.shortcut_text(a));
        let mut v: Vec<(bool, &'static str, Option<String>, Cmd)> = vec![
            (true, "Ouvrir le dossier du jeu…", None, Cmd::OpenGame),
            (game, "Nouvelle carte…", sc(KeyAction::NewMap), Cmd::NewMap),
            (game, "Cartes en miniatures", sc(KeyAction::Thumbnails), Cmd::Thumbnails),
            (map, "Fermer la carte", sc(KeyAction::CloseMap), Cmd::CloseMap),
            (map, "Enregistrer", sc(KeyAction::Save), Cmd::Save),
            (map, "Enregistrer sous…", None, Cmd::SaveAs),
            (map, "Exporter une image…", None, Cmd::ExportImage),
            (map, "Enregistrer et jouer", Some("F5".into()), Cmd::Play),
            (true, "Options…", sc(KeyAction::Options), Cmd::Options),
            (true, "Quitter", None, Cmd::Quit),
            (game, "Générer une carte…", None, Cmd::GenerateMap),
            (map, "Mode édition", None, Cmd::EditMode),
            (map && self.edit.can_undo(), "Annuler", sc(KeyAction::Undo), Cmd::Undo),
            (map && self.edit.can_redo(), "Rétablir", sc(KeyAction::Redo), Cmd::Redo),
            (map, "Historique…", sc(KeyAction::History), Cmd::History),
            (map, "Rechercher un objet…", sc(KeyAction::Find), Cmd::Find),
            (game, "Bibliothèque de motifs…", None, Cmd::Library),
            (map, "Vérifier la carte…", sc(KeyAction::Check), Cmd::Check),
            (game && !self.analysis.running(), "Analyser les tuiles de toutes les cartes", None, Cmd::Analyze),
            (game, "Textes (.msg)…", None, Cmd::Msg),
            (game, "Cartes du jeu (maps.txt)…", None, Cmd::MapsTxt),
            (game, "Carte du monde…", None, Cmd::WorldMap),
            (game, "Liaisons entre cartes…", None, Cmd::Links),
            (true, "Repères (sorties, scripts…)", None, Cmd::Markers),
            (true, "Minicarte", None, Cmd::Minimap),
            (true, "Grille hexagonale", None, Cmd::Grid),
            (true, "Limites de défilement (.edg)", None, Cmd::Edges),
            (true, "Éclairage (halos des lumières)", None, Cmd::Lights),
            (true, "Accessibilité (hexagones bloqués et atteignables)", None, Cmd::Walk),
            (map, "Aperçu du jeu", sc(KeyAction::Preview), Cmd::Preview),
            (true, "Animer la palette (eau, feu, écrans…)", None, Cmd::AnimatePalette),
            (true, "Surligner les objets avec un script", None, Cmd::Scripted),
            (true, "Légende des repères…", None, Cmd::Legend),
            (map, "Ajuster à la fenêtre", sc(KeyAction::Fit), Cmd::Fit),
            (true, "Journal…", None, Cmd::Log),
            (true, "Panneau des cartes", None, Cmd::LeftPanel),
            (true, "Panneau d'édition et d'infos", None, Cmd::RightPanel),
            (map && self.edit.enabled, "Verrouiller la sélection", sc(KeyAction::LockSelection), Cmd::LockSelection),
            (true, "Personnaliser la barre d'outils…", None, Cmd::CustomizeToolbar),
        ];
        // Un outil par entrée : « Outil : Sols »…
        let tools: Vec<(bool, String, Cmd)> = Tool::ALL.iter().map(|(tool, name)| (map, format!("{} {}", t("Outil :"), t(name)), Cmd::ToolTool(*tool))).collect();
        let mut out: Vec<Entry> = v.drain(..).filter(|(ok, ..)| *ok).map(|(_, label, shortcut, cmd)| Entry { label: t(label).to_string(), shortcut, cmd }).collect();
        out.extend(tools.into_iter().filter(|(ok, ..)| *ok).map(|(_, label, cmd)| Entry { label, shortcut: None, cmd }));
        out
    }

    fn run_command(&mut self, cmd: Cmd, ctx: &egui::Context) {
        match cmd {
            Cmd::OpenGame => self.open_dialog(crate::file_dialog::Purpose::OpenGame),
            Cmd::NewMap => self.open_new_map_dialog(),
            Cmd::Thumbnails => self.toggle_thumbnails(ctx),
            Cmd::CloseMap => self.request_close(),
            Cmd::Save => {
                self.save_current();
            }
            Cmd::SaveAs => self.save_current_as(),
            Cmd::ExportImage => self.export.open = true,
            Cmd::Play => self.request_play(),
            Cmd::Options => self.prefs_open = true,
            Cmd::Quit => {
                self.quit_requested();
                if self.confirm.is_none() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Cmd::GenerateMap => self.open_generator(),
            Cmd::EditMode => self.edit.enabled = !self.edit.enabled,
            Cmd::Undo => self.undo(),
            Cmd::Redo => self.redo(),
            Cmd::History => self.history_open = true,
            Cmd::Find => self.find.open = true,
            Cmd::Library => self.library.open = true,
            Cmd::Check => {
                self.check.open = true;
                self.run_check();
            }
            Cmd::Analyze => self.start_tile_analysis(ctx),
            Cmd::Msg => self.msg.open = true,
            Cmd::MapsTxt => self.open_maps_txt(),
            Cmd::WorldMap => self.mode = Mode::World,
            Cmd::Links => self.links.open = true,
            Cmd::Markers => self.show_markers = !self.show_markers,
            Cmd::Minimap => self.minimap.on = !self.minimap.on,
            Cmd::Grid => self.show_grid = !self.show_grid,
            Cmd::Edges => self.show_edges = !self.show_edges,
            Cmd::Lights => self.show_lights = !self.show_lights,
            Cmd::Walk => self.walk.on = !self.walk.on,
            Cmd::Preview => self.preview.on = !self.preview.on,
            Cmd::AnimatePalette => self.anim_on = !self.anim_on,
            Cmd::Scripted => self.show_scripted = !self.show_scripted,
            Cmd::Legend => self.legend_open = true,
            Cmd::Fit => self.needs_fit = true,
            Cmd::Log => self.log.open = true,
            Cmd::LeftPanel => self.show_left = !self.show_left,
            Cmd::RightPanel => self.show_right = !self.show_right,
            Cmd::LockSelection => self.toggle_selection_lock(),
            Cmd::CustomizeToolbar => self.toolbar_dialog = true,
            Cmd::ToolTool(tool) => {
                self.edit.enabled = true;
                self.edit.set_tool(tool);
            }
        }
    }

    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let entries = self.palette_entries();
        let words: Vec<String> = self.palette.query.to_lowercase().split_whitespace().map(str::to_string).collect();
        let shown: Vec<&Entry> = entries.iter().filter(|e| words.iter().all(|w| e.label.to_lowercase().contains(w.as_str()))).take(14).collect();
        self.palette.selected = self.palette.selected.min(shown.len().saturating_sub(1));
        let (down, up, enter) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter)));
        if down && !shown.is_empty() {
            self.palette.selected = (self.palette.selected + 1) % shown.len();
        }
        if up && !shown.is_empty() {
            self.palette.selected = (self.palette.selected + shown.len() - 1) % shown.len();
        }
        let mut run: Option<Cmd> = None;
        let selected = self.palette.selected;
        let modal = egui::Modal::new(egui::Id::unique("command_palette")).show(ctx, |ui| {
            ui.set_width(520.0);
            let edit = ui.add(egui::TextEdit::singleline(&mut self.palette.query).hint_text(t("Tapez une commande…")).desired_width(f32::INFINITY));
            edit.request_focus();
            if edit.changed() {
                self.palette.selected = 0;
            }
            ui.add_space(6.0);
            if shown.is_empty() {
                ui.weak(t("Aucune commande ne correspond."));
            }
            for (i, e) in shown.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
                if i == selected || resp.hovered() {
                    ui.painter().rect_filled(rect, 5.0, ui.visuals().selection.bg_fill.gamma_multiply(if i == selected { 1.0 } else { 0.5 }));
                }
                ui.painter().text(rect.left_center() + egui::vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, &e.label, egui::FontId::proportional(14.5), ui.visuals().text_color());
                if let Some(s) = &e.shortcut {
                    ui.painter().text(rect.right_center() - egui::vec2(10.0, 0.0), egui::Align2::RIGHT_CENTER, s, egui::FontId::proportional(12.0), ui.visuals().weak_text_color());
                }
                if resp.clicked() {
                    run = Some(e.cmd);
                }
            }
            if enter && let Some(e) = shown.get(selected) {
                run = Some(e.cmd);
            }
        });
        if modal.should_close() {
            self.palette.open = false;
        }
        if let Some(cmd) = run {
            self.palette.open = false;
            self.run_command(cmd, ctx);
        }
    }
}
