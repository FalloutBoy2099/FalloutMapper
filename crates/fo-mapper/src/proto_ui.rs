//! Éditeur chirurgical de prototypes (`.pro`) : modifie les champs d'en-tête et enregistre sans perte dans `data/proto/`.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui;
use fo_core::formats::{ObjectType, ProtoPatch};
use fo_core::map::flags;

pub(crate) struct ProtoEditorState {
    pub open: bool,
    pub family: ObjectType,
    pub filter: String,
    pub selected_pid: Option<u32>,
    pub msg_id: i32,
    pub fid_hex: String,
    pub light_distance: i32,
    pub light_intensity: i32,
    pub flags: u32,
    pub script_id: i32,
    pub message: Option<String>,
}

impl Default for ProtoEditorState {
    fn default() -> Self {
        Self {
            open: false,
            family: ObjectType::Scenery,
            filter: String::new(),
            selected_pid: None,
            msg_id: 0,
            fid_hex: String::new(),
            light_distance: 0,
            light_intensity: 0,
            flags: 0,
            script_id: -1,
            message: None,
        }
    }
}

const PROTO_FLAGS: [(&str, u32); 10] = [
    ("Plat (FLAT)", flags::FLAT),
    ("Ne bloque pas (NO_BLOCK)", flags::NO_BLOCK),
    ("Multi-hexagones (MULTIHEX)", flags::MULTIHEX),
    ("Masqué (HIDDEN)", flags::HIDDEN),
    ("Transp. rouge (TRANS_RED)", flags::TRANS_RED),
    ("Transp. mur (TRANS_WALL)", flags::TRANS_WALL),
    ("Transp. verre (TRANS_GLASS)", flags::TRANS_GLASS),
    ("Transp. vapeur (TRANS_STEAM)", flags::TRANS_STEAM),
    ("Transp. énergie (TRANS_ENERGY)", flags::TRANS_ENERGY),
    ("Les tirs traversent (SHOOT_THRU)", flags::SHOOT_THRU),
];

impl MapperApp {
    pub(crate) fn open_proto_editor(&mut self, pid: u32) {
        if let Some(ty) = ObjectType::from_index(pid >> 24)
            && ty != ObjectType::Tile
        {
            self.proto_editor.family = ty;
        }
        self.proto_editor.open = true;
        self.load_proto_into_editor(pid);
    }

    fn load_proto_into_editor(&mut self, pid: u32) {
        let Some(g) = &self.game else { return };
        if let Some(info) = g.data.proto_info(pid) {
            self.proto_editor.selected_pid = Some(pid);
            self.proto_editor.msg_id = info.msg_id;
            self.proto_editor.fid_hex = format!("{:08X}", info.fid);
            self.proto_editor.light_distance = info.light_distance;
            self.proto_editor.light_intensity = info.light_intensity;
            self.proto_editor.flags = info.flags;
            self.proto_editor.script_id = info.script_id;
            self.proto_editor.message = None;
        }
    }

    pub(crate) fn proto_editor_window(&mut self, ctx: &egui::Context) {
        if !self.proto_editor.open {
            return;
        }
        let mut open = self.proto_editor.open;
        let mut pick_pid = None;
        let mut do_save = false;

        let entries: Vec<(u32, String)> = self
            .game
            .as_ref()
            .map(|g| {
                let dir = self.proto_editor.family.dir_name();
                let list = g.data.list(&format!("proto/{dir}/{dir}.lst"));
                let needle = self.proto_editor.filter.to_lowercase();
                (1..=list.len())
                    .filter_map(|n| {
                        let pid = ((self.proto_editor.family as u32) << 24) | n as u32;
                        let file = &list[n - 1];
                        let label = format!("{pid:08X}  {file}");
                        (needle.is_empty() || label.to_lowercase().contains(&needle))
                            .then_some((pid, label))
                    })
                    .take(200)
                    .collect()
            })
            .unwrap_or_default();

        egui::Window::new(t("Prototypes (.pro)…"))
            .open(&mut open)
            .resizable(true)
            .default_size([560.0, 440.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for ty in [
                        ObjectType::Item,
                        ObjectType::Critter,
                        ObjectType::Scenery,
                        ObjectType::Wall,
                        ObjectType::Misc,
                    ] {
                        if ui
                            .selectable_value(&mut self.proto_editor.family, ty, t(ty.label()))
                            .changed()
                        {
                            self.proto_editor.selected_pid = None;
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.proto_editor.filter)
                        .hint_text(t("Filtrer par PID ou fichier…"))
                        .desired_width(f32::INFINITY),
                );
                ui.separator();
                ui.columns(2, |cols| {
                    egui::ScrollArea::vertical()
                        .id_salt("proto_list")
                        .max_height(320.0)
                        .show(&mut cols[0], |ui| {
                            for (pid, label) in &entries {
                                let sel = self.proto_editor.selected_pid == Some(*pid);
                                if ui.selectable_label(sel, label).clicked() {
                                    pick_pid = Some(*pid);
                                }
                            }
                        });
                    let ui = &mut cols[1];
                    if let Some(pid) = self.proto_editor.selected_pid {
                        ui.strong(format!("PID {pid:08X}"));
                        egui::Grid::new("proto_fields")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label("FID (hex) :");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.proto_editor.fid_hex)
                                        .desired_width(110.0),
                                );
                                ui.end_row();
                                ui.label("Message ID :");
                                ui.add(
                                    crate::stepper::Stepper::new(&mut self.proto_editor.msg_id)
                                        .range(-1..=999_999),
                                );
                                ui.end_row();
                                ui.label("Rayon lumière :");
                                ui.add(
                                    crate::stepper::Stepper::new(
                                        &mut self.proto_editor.light_distance,
                                    )
                                    .range(0..=8),
                                );
                                ui.end_row();
                                ui.label("Intensité :");
                                ui.add(
                                    crate::stepper::Stepper::new(
                                        &mut self.proto_editor.light_intensity,
                                    )
                                    .range(0..=65_536),
                                );
                                ui.end_row();
                                if matches!(
                                    self.proto_editor.family,
                                    ObjectType::Item | ObjectType::Scenery | ObjectType::Critter
                                ) {
                                    ui.label("Script ID :");
                                    ui.add(
                                        crate::stepper::Stepper::new(
                                            &mut self.proto_editor.script_id,
                                        )
                                        .range(-1..=0x7FFF_FFFF),
                                    );
                                    ui.end_row();
                                }
                            });
                        ui.collapsing("Drapeaux", |ui| {
                            for (label, bit) in PROTO_FLAGS {
                                let mut on = self.proto_editor.flags & bit != 0;
                                if ui.checkbox(&mut on, label).changed() {
                                    if on {
                                        self.proto_editor.flags |= bit;
                                    } else {
                                        self.proto_editor.flags &= !bit;
                                    }
                                }
                            }
                        });
                        ui.add_space(6.0);
                        if ui.button(t("Enregistrer")).clicked() {
                            do_save = true;
                        }
                    } else {
                        ui.label("Sélectionnez un prototype à gauche.");
                    }
                    if let Some(msg) = &self.proto_editor.message {
                        ui.separator();
                        ui.label(msg);
                    }
                });
            });

        self.proto_editor.open = open;
        if let Some(pid) = pick_pid {
            self.load_proto_into_editor(pid);
        }
        if do_save && let Some(pid) = self.proto_editor.selected_pid {
            let fid = u32::from_str_radix(
                self.proto_editor
                    .fid_hex
                    .trim()
                    .trim_start_matches("0x")
                    .trim_start_matches("0X"),
                16,
            );
            match (fid, &self.game) {
                (Ok(fid), Some(g)) => {
                    let has_script = matches!(
                        self.proto_editor.family,
                        ObjectType::Item | ObjectType::Scenery | ObjectType::Critter
                    );
                    let patch = ProtoPatch {
                        msg_id: Some(self.proto_editor.msg_id),
                        fid: Some(fid),
                        light_distance: Some(self.proto_editor.light_distance),
                        light_intensity: Some(self.proto_editor.light_intensity),
                        flags: Some(self.proto_editor.flags),
                        script_id: has_script.then_some(self.proto_editor.script_id),
                    };
                    match g.data.save_proto_patch(pid, &patch) {
                        Ok(path) => {
                            let msg = format!("Enregistré : {}", path.display());
                            self.proto_editor.message = Some(msg.clone());
                            self.status = msg;
                        }
                        Err(e) => self.proto_editor.message = Some(format!("Erreur : {e}")),
                    }
                }
                (Err(_), _) => {
                    self.proto_editor.message = Some("FID hexadécimal invalide.".into());
                }
                (_, None) => {}
            }
        }
    }
}
