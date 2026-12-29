//! The Settings window in the looks that are not a terminal's: a sheet
//! over the dimmed window, with the nav of its panes at its left and the
//! pane's options in rows, each with a control that changes it (the Agents
//! pane is `agents.rs`'s). Under the rows, the footer says where the file
//! is and what can be done with it.

use egui::{CornerRadius, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use crate::app::Work;
use crate::i18n::{Locale, Msgid, msgid, ngettext};
use crate::keymap::{Command, Keymap, Layout};
use crate::model::{Action, SettingsDialog, SettingsPane};
use crate::settings::{
    Autocomplete, Commas, EditorKeys, EnvBar, FontSizes, Idle, Indent, KeywordCase, Launch,
    LineNumbers, LookChoice, Mode, NewTab, OptionId, OptionValue, RowHeight, RunScope, Settings,
    TableList, ThemeChoice, Timestamps, UiScale, UpdateCheck, Zone,
};
use crate::theme::{DataFace, Look, Palette, Typeface};
use crate::typography::{Laid, Text, TextRole};
use crate::ui::focus::{self, Ring};
use crate::ui::menu;
use crate::ui::sql_editor;
use crate::ui::value_tags::slot_colors;
use crate::ui::widgets::{self, Segment};

use super::{label, said, sample_timestamp, small_print, zone_text};

/// The sheet at its widest and at its tallest, and what it leaves of the
/// window at each side.
const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 920.0;
const MARGIN: f32 = 40.0;
/// The nav, its padding, and one of its items.
const NAV: f32 = 210.0;
const NAV_PAD: egui::Vec2 = vec2(10.0, 14.0);
const NAV_ITEM: f32 = 28.0;
/// How much further General is from Changed than one item is from the
/// next: the rule between them, with 8 over it and 8 under it, less the 2
/// that two items always have between them.
const NAV_RULE: f32 = NAV_RULE_GAP + 1.0 + NAV_RULE_GAP - 2.0;
/// From Changed to the rule under it, and from the rule to General.
const NAV_RULE_GAP: f32 = 8.0;
/// The count pill of Changed: its height, which is its least width, and
/// the room at each side of its number.
const PILL: f32 = 18.0;
const PILL_PAD: f32 = 6.0;
/// The content's padding: over the title, and at its sides.
const TOP: f32 = 22.0;
const SIDE: f32 = 28.0;
/// A row: its label's column, the gap after it, and the space over and
/// under what it holds.
const LABEL: f32 = 300.0;
pub(super) const GAP: f32 = 16.0;
const ROW_PAD: f32 = 9.0;
/// What a narrow sheet keeps for the controls: the label's column gives
/// way to them.
const CONTROLS: f32 = 210.0;
/// Between a control and its hint.
pub(super) const HINT_GAP: f32 = 12.0;
/// The page size menu's button.
pub(super) const MENU: f32 = 120.0;
/// What a dropdown's words leave of its width: its insets, its mark and
/// the gap before the mark.
const MENU_CHROME: f32 = 38.0;
/// The zone's menu: as wide as the artboard's, for `System · America/…`.
const ZONE_MENU: f32 = 220.0;
/// The data font's menu and its size's, as wide as the artboard's. A
/// narrow sheet takes from the font's, down to the least it has.
const FONT_MENU: f32 = 220.0;
const FONT_MENU_MIN: f32 = 100.0;
const SIZE_MENU: f32 = 90.0;
/// The interface scale's menu, as wide as the board's.
const SCALE_MENU: f32 = 200.0;
/// Between the data font's menu and its size's.
const MENU_GAP: f32 = 12.0;
/// How tall the zone menu's list of zones is at most: it scrolls.
const ZONE_LIST: f32 = 240.0;
/// A segment's height, and the switch's.
const SEGMENT: f32 = 22.0;
const SWITCH: f32 = 18.0;
/// A theme tile's window, and the space round it inside the tile's ring.
const TILE: egui::Vec2 = vec2(120.0, 72.0);
const TILE_PAD: f32 = 6.0;
/// What a short window leaves of the rows at the least: about one of them.
const ROWS_MIN: f32 = 56.0;
/// The footer: the space over and under what it says, and between its
/// parts.
const FOOT_PAD: f32 = 12.0;
const FOOT_GAP: f32 = 12.0;
/// Between "Stored in" and the path: a space.
const WORD_GAP: f32 = 4.0;
/// Under the footer's line about ignored lines.
const WARNING_GAP: f32 = 4.0;
/// How tall a link is to the pointer.
const LINK: f32 = 18.0;

/// How the sheet draws: the look, the palette and the language.
#[derive(Clone, Copy)]
pub(super) struct Skin<'a> {
    pub(super) look: &'a Look,
    pub(super) palette: &'a Palette,
    pub(super) locale: Locale,
    /// The computer's zone's name, which the System zone writes beside it.
    pub(super) system: Option<&'a str>,
    /// The system's first language, which the System language follows.
    pub(super) language: Option<&'a crate::i18n::LanguageTag>,
    /// The zone database's names, which the zone menu lists: none until
    /// the backend has read it.
    pub(super) zones: &'a [String],
    /// The saved connections, which On launch lists.
    pub(super) connections: &'a [crate::connections::SavedConnection],
    /// The data fonts beyond the bundled faces, on macOS.
    pub(super) fonts: DataFonts<'a>,
    /// The option quick open opened the window at, whose row is on the
    /// selection's ground, and whether it is still to be scrolled to and
    /// given the keyboard.
    pub(super) asked: Option<(OptionId, bool)>,
}

/// The installed fonts macOS's data font menu lists after the bundled
/// faces, and the one the settings name where nothing draws it.
#[derive(Clone, Copy)]
pub(super) struct DataFonts<'a> {
    /// The installed monospace families: none until the backend has
    /// listed them.
    pub(super) installed: &'a [String],
    /// The font the settings name, where it is no bundled face and no
    /// installed one is read or on its way
    /// ([`App::data_font_missing`](crate::app::App::data_font_missing)):
    /// the default is drawn in its place.
    pub(super) missing: Option<&'a str>,
}

impl Skin<'_> {
    /// `text` translated.
    pub(super) fn say(&self, text: Msgid) -> String {
        text.say(self.locale).into_owned()
    }
}

/// What the sheet reads of the app beside its skin and the dialog, built
/// by `settings::sheet_asked`.
pub(super) struct Asked<'a> {
    /// The Keyboard pane's shortcuts, and what its footer counts changed.
    pub(super) keymap: &'a Keymap,
    /// The lines of the settings file that could not be read.
    pub(super) ignored: &'a [usize],
    /// The settings as the window shows them (`settings::shown`).
    pub(super) shown: Settings,
    /// What the Agents pane says beside the settings, while it is the pane.
    pub(super) server: Option<super::programs::Server>,
    /// Whether a connection window is open, which Show History, Show
    /// activity and Show log need.
    pub(super) window: bool,
    /// What is known of the AI assistant's key, which its pane says.
    pub(super) assistant: &'a crate::app::Assistant,
    /// Where updates stand, which the nav's dot and the Updates pane read.
    pub(super) status: super::updates::Status<'a>,
    /// The settings file's path as the window writes it.
    pub(super) path: String,
    /// What a restart would interrupt: asked only while the Updates card
    /// is held.
    pub(super) interrupted: &'a dyn Fn() -> Vec<Work>,
    /// Settings › Changed's rows, each with whether it still differs: the
    /// pane lists them and the nav counts those that do.
    pub(super) changed: Vec<(crate::changed::ChangedRow, bool)>,
}

/// The sheet over the dimmed window, drawn as `skin` has it: the nav, the
/// pane `dialog` shows with what the app answered in `asked`, and the
/// footer. What its controls, Escape and a click outside it do is pushed
/// into `actions`.
pub(super) fn show(
    ctx: &egui::Context,
    skin: &Skin,
    dialog: &SettingsDialog,
    asked: &Asked,
    actions: &mut Vec<Action>,
) {
    let resetting = dialog.resetting;
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 2.0 * MARGIN).max(NAV + 320.0);
    // One height for every pane, whatever it holds: switching panes moves
    // neither the footer nor the sheet.
    let height = HEIGHT.min(screen.height() - 2.0 * MARGIN);
    let id = egui::Id::unique("settings");
    // Its parts fill it edge to edge: no margin of its own. The shadow is
    // the connection dialog's, the app's other sheet.
    let frame = egui::Frame::new()
        .fill(skin.palette.window)
        .corner_radius(CornerRadius::same(skin.look.dialog_radius))
        .stroke(Stroke::new(1.0, skin.palette.border))
        .shadow(egui::epaint::Shadow {
            offset: [0, 24],
            blur: 64,
            spread: 0,
            color: skin.palette.shadow,
        });
    // Whole on the first frame it paints, as the connection dialog is:
    // through a fade the window would show in every row of a sheet this
    // large.
    let area = egui::Modal::default_area(id).fade_in(false);
    let modal = widgets::modal(id, skin.look, skin.palette)
        .frame(frame)
        .area(area)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let room = ui.available_rect_before_wrap();
            // The nav is as tall as the content and the footer, which are
            // laid out after it: its fill waits here, under its words, for
            // that height.
            let fill = ui.painter().add(egui::Shape::Noop);
            let offered = super::updates::offered(asked.status);
            let changed = asked.changed.iter().filter(|(_, now)| *now).count();
            nav(ui, (room.min, offered, changed), dialog.pane, skin, actions);
            // No bottom of its own: its rows end where `content` is told to
            // end them. The sheet's bottom is the one the frame before left
            // it, and rows held to that would get their height back a
            // footer's worth in a frame once the window had grown.
            let pane = Rect::from_min_max(
                pos2(room.left() + NAV + SIDE, room.top() + TOP),
                pos2(room.right() - SIDE, f32::INFINITY),
            );
            // The footer's height before the content's: a window too short
            // for the sheet takes from the rows, which scroll, and the
            // footer stays.
            let ignored = ignored_lines(ui, asked.ignored, pane.width(), skin);
            let held = changed_asks(dialog, asked, skin)
                .and_then(|asks| under_line(ui, &asks, pane.x_range(), skin));
            let foot = footer_height(ui, ignored.as_ref(), skin)
                + held.as_ref().map_or(0.0, |under| HELD_GAP + under.laid.height().ceil());
            let limit = room.top() + height - foot;
            let builder = egui::UiBuilder::new().id_salt("content").max_rect(pane);
            let mut pane = ui.new_child(builder.layout(egui::Layout::top_down(egui::Align::Min)));
            let show_history = skin.say(msgid("Show History"));
            let no_window = skin.say(msgid("Open a connection to see its history"));
            match dialog.pane {
                SettingsPane::Changed => super::changed_sheet::content(
                    &mut pane, asked, dialog, limit, skin, actions,
                ),
                SettingsPane::General => content(
                    &mut pane,
                    (msgid("General"), Some(GENERAL)),
                    (SettingsPane::General.sections(), Preview::None, None),
                    // As the window shows them: what the look has where the
                    // settings do not say (the grouping of numbers).
                    &asked.shown,
                    limit,
                    skin,
                    actions,
                ),
                SettingsPane::Appearance => content(
                    &mut pane,
                    (msgid("Appearance"), Some(APPEARANCE)),
                    (SettingsPane::Appearance.sections(), Preview::Grid, None),
                    &asked.shown,
                    limit,
                    skin,
                    actions,
                ),
                SettingsPane::Editor => content(
                    &mut pane,
                    (
                        msgid("Editor"),
                        Some(
                            msgid("The SQL editor: how queries run, how typing behaves, and what is remembered."),
                        ),
                    ),
                    (
                        SettingsPane::Editor.sections(),
                        Preview::Editor,
                        // Show History, which shows the window's tab.
                        Some((
                            OptionId::HistoryKeep,
                            After {
                                text: &show_history,
                                disabled: (!asked.window).then_some(&*no_window),
                                action: Action::ShowHistoryFromSettings,
                            },
                        )),
                    ),
                    &asked.shown,
                    limit,
                    skin,
                    actions,
                ),
                SettingsPane::Keyboard => super::keyboard_sheet::content(
                    &mut pane,
                    asked.keymap,
                    &dialog.keyboard,
                    limit,
                    skin,
                    actions,
                ),
                SettingsPane::Assistant => super::assistant::content(
                    &mut pane,
                    super::assistant::Status {
                        assistant: asked.assistant,
                        typed: &dialog.ai_key.0,
                    },
                    &asked.shown,
                    limit,
                    skin,
                    actions,
                ),
                SettingsPane::Agents => {
                    if let Some(server) = &asked.server {
                        super::agents::content(
                            &mut pane,
                            &asked.shown,
                            (server, asked.window),
                            &dialog.cli_test,
                            limit,
                            skin,
                            actions,
                        );
                    }
                }
                SettingsPane::Updates => super::updates::content(
                    &mut pane,
                    asked.status,
                    &asked.shown,
                    asked.interrupted,
                    limit,
                    skin,
                    actions,
                ),
            }
            let rows = pane.min_rect().bottom();
            // Lower than the rows' end, unless a window too short for even
            // `ROWS_MIN` of them leaves the sheet shorter than that.
            let bottom = limit.max(rows) + foot;
            // The last row leaves its rule to the footer's: where there is
            // room between them, it has one of its own. The preview, which
            // ends the Appearance and Editor panes, has its border, and so
            // has the last group of Agents & CLI.
            let bordered = matches!(
                dialog.pane,
                SettingsPane::Appearance | SettingsPane::Editor | SettingsPane::Agents
            );
            if rows < limit - 0.5 && !bordered {
                let across = egui::Rangef::new(room.left() + NAV + SIDE, room.right() - SIDE);
                widgets::hline(ui, across, rows - 0.5, skin.palette.surface);
            }
            ui.allocate_rect(room.with_max_y(bottom), Sense::hover());
            let under = Rect::from_min_max(
                pos2(room.left() + NAV, bottom - foot),
                pos2(room.right(), bottom),
            );
            let laid = (ignored.as_ref(), held.as_ref());
            footer(ui, under, dialog, asked, laid, skin, actions);
            let side = Rect::from_min_max(room.min, pos2(room.left() + NAV, bottom));
            // The sheet's own corners, inside its border.
            let radius = skin.look.dialog_radius.saturating_sub(1);
            let corners = CornerRadius {
                nw: radius,
                sw: radius,
                ..CornerRadius::ZERO
            };
            ui.painter().set(
                fill,
                egui::epaint::RectShape::filled(side, corners, skin.palette.panel),
            );
            widgets::vline(ui, side.right() - 0.5, side.y_range(), skin.palette.outline);
        });
    // Escape closes the sheet, and so does a click outside it, which is all
    // a pointer has to leave it with: unless they are closing the open menu
    // first. While the footer asks, they answer that first: no.
    let escape = egui::Key::Escape;
    if modal.is_top_modal
        && !modal.any_popup_open
        && (modal.backdrop_response.clicked()
            || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, escape)))
    {
        actions.push(if resetting {
            Action::ConfirmResetSettings(false)
        } else if dialog.history_question.is_some() {
            Action::AnswerHistoryQuestion(false)
        } else if dialog.keyboard.resetting {
            Action::AskResetAllKeys(false)
        } else {
            Action::CloseDialog
        });
    }
}

/// The window's name and its panes, down the left from `corner`, the one
/// shown filled: a click shows another. Changed comes first, with how many
/// rows are `changed` in a pill, and a rule under it. Updates has a dot
/// while a newer version is `offered`.
fn nav(
    ui: &mut Ui,
    (corner, offered, changed): (egui::Pos2, bool, usize),
    shown: SettingsPane,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let role = TextRole::StateTitle;
    let line = role.row_height(ui.ctx(), look.faces);
    let top = corner.y + NAV_PAD.y;
    widgets::paint_label(
        ui,
        corner.x + NAV_PAD.x + 10.0,
        top + line / 2.0,
        Text::one(look, role, &skin.say(msgid("Settings")), palette.text),
    );
    for (index, pane) in SettingsPane::listed().iter().copied().enumerate() {
        // Up to the nav's rule at the right, 2 apart. The panes after
        // Changed are under its rule.
        let ruled = if index > 0 { NAV_RULE } else { 0.0 };
        let item = Rect::from_min_size(
            pos2(
                corner.x + NAV_PAD.x,
                top + line + 10.0 + index as f32 * (NAV_ITEM + 2.0) + ruled,
            ),
            vec2(NAV - 1.0 - 2.0 * NAV_PAD.x, NAV_ITEM),
        );
        let on = pane == shown;
        let name = if pane == SettingsPane::Changed && changed > 0 {
            changed_count_name(skin.locale, changed)
        } else {
            skin.say(pane.name())
        };
        let button = ui.interact(item, ui.scope_id().with(pane.name()), Sense::click());
        button.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
        if button.clicked() && !on {
            actions.push(Action::ShowSettingsPane(pane));
        }
        let (fill, role, color) = if on {
            (
                palette.selection,
                TextRole::UiBodyStrong,
                palette.accent_hover,
            )
        } else if button.hovered() {
            (palette.surface_hover, TextRole::UiBody, palette.text)
        } else {
            (egui::Color32::TRANSPARENT, TextRole::UiBody, palette.text)
        };
        ui.painter().rect_filled(item, CornerRadius::same(5), fill);
        widgets::paint_text(
            ui,
            item.left() + 8.0,
            item.center().y,
            Text::one(look, role, &skin.say(pane.name()), color),
        );
        if pane == SettingsPane::Changed {
            if changed > 0 {
                count_pill(ui, item, changed, skin);
            }
            // The rule between Changed and the panes it gathers from, as
            // far in as the items' words.
            let across = egui::Rangef::new(item.left() + 8.0, item.right() - 8.0);
            widgets::hline(
                ui,
                across,
                item.bottom() + NAV_RULE_GAP + 0.5,
                palette.outline,
            );
        }
        if pane == SettingsPane::Updates && offered {
            let dot =
                Rect::from_center_size(pos2(item.right() - 12.0, item.center().y), vec2(7.0, 7.0));
            ui.painter()
                .circle_filled(dot.center(), 3.5, palette.accent);
            widgets::announce(ui, dot, &skin.say(msgid("Update available")));
        }
        // An item of a list: the ring is inside its fill, as a row's is.
        focus::hint(ui, &button, item, Ring::Inset { radius: 5 });
    }
}

/// How many rows are changed, in an accent pill at the right of `item`,
/// where Updates has its dot. The item's name says the number to a screen
/// reader.
fn count_pill(ui: &Ui, item: Rect, count: usize, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let number = crate::i18n::number(skin.locale, count);
    let role = TextRole::Tag;
    let width = (role.width(ui.ctx(), look.faces, &number) + 2.0 * PILL_PAD)
        .ceil()
        .max(PILL);
    let pill = Rect::from_min_size(
        pos2(item.right() - 8.0 - width, item.center().y - PILL / 2.0),
        vec2(width, PILL),
    );
    ui.painter()
        .rect_filled(pill, CornerRadius::from(PILL / 2.0), palette.accent);
    Text::one(look, role, &number, palette.on_accent)
        .layout(ui.ctx())
        .paint_center(ui.painter(), pill.center());
}

/// What the General pane says under its title.
const GENERAL: Msgid =
    msgid("How Tabletist starts, shows data and protects your work. Changes apply right away.");
/// What the Appearance pane says under its title.
const APPEARANCE: Msgid =
    msgid("Theme, type and how dense the grid is. The preview updates as you change things.");

/// The preview that ends a pane, where it has one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Preview {
    None,
    /// Appearance's: a connection's bar and two rows of a table.
    Grid,
    /// Editor's: the SQL editor over the boards' query.
    Editor,
}

/// A pane's sections, each its heading and its options; the preview it
/// has; and the button after one of its rows.
type Sections<'a> = (
    &'a [(Msgid, &'a [OptionId])],
    Preview,
    Option<(OptionId, After<'a>)>,
);

/// The tab: its title, what it is for where it says, and its options under
/// the heading of each group, then the preview where it has one. The rows
/// end at `limit` at the latest, and scroll when they are taller than that
/// leaves them.
#[allow(clippy::too_many_arguments)] // one pane: what it says, what it shows, what it pushes
fn content(
    ui: &mut Ui,
    (title, about): (Msgid, Option<Msgid>),
    (sections, preview, mut after): Sections<'_>,
    settings: &Settings,
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    widgets::label(
        ui,
        TextRole::DialogTitle,
        &skin.say(title),
        palette.text,
        look,
    );
    if let Some(about) = about {
        ui.add_space(2.0);
        // Wrapped to the pane: a narrow sheet would otherwise grow as wide
        // as the line, and its rows with it.
        Text::one(look, TextRole::UiBody, &skin.say(about), palette.dim)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui);
    }
    ui.add_space(6.0 + 14.0);
    let Some((first, _)) = sections.first() else {
        return;
    };
    // The first heading stays over the rows as they scroll; the others
    // scroll with their rows, 14 under the last row before them.
    widgets::section_label(&said(ui.ctx(), look, skin.locale, *first), look, palette)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(2.0);
    let options: Vec<OptionId> = sections
        .iter()
        .flat_map(|(_, options)| options.iter().copied())
        .collect();
    let column = label_column(ui, &options, skin);
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    egui::ScrollArea::vertical()
        .id_salt("rows")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            // The last row stands on the footer's rule: one of its own
            // right over that would read as a double line.
            let last = options.len() - 1;
            let mut index = 0;
            for (nth, (heading, options)) in sections.iter().enumerate() {
                if nth > 0 {
                    ui.add_space(14.0);
                    widgets::section_label(
                        &said(ui.ctx(), look, skin.locale, *heading),
                        look,
                        palette,
                    )
                    .layout(ui.ctx())
                    .label(ui);
                    ui.add_space(2.0);
                }
                for option in options.iter().copied() {
                    if option == OptionId::Look {
                        // Beside the theme's tiles: see `tiles`.
                    } else if option == OptionId::Theme {
                        // A sheet too narrow to have the look's control
                        // beside the tiles has its row under them.
                        if !tiles(ui, settings, skin, actions) {
                            row(
                                ui,
                                OptionId::Look,
                                true,
                                column,
                                settings,
                                skin,
                                actions,
                                None,
                            );
                        }
                    } else {
                        // The button after the one row that has one.
                        let beside = after
                            .take_if(|(with, _)| *with == option)
                            .map(|(_, after)| after);
                        row(
                            ui,
                            option,
                            index < last,
                            column,
                            settings,
                            skin,
                            actions,
                            beside,
                        );
                    }
                    index += 1;
                }
            }
            // Under the options, 14 under the last of them, the preview,
            // and 14 under it.
            if preview != Preview::None {
                let name = skin.say(msgid("Preview"));
                ui.add_space(14.0);
                widgets::section_label(&name, look, palette)
                    .layout(ui.ctx())
                    .label(ui);
                ui.add_space(2.0);
                if preview == Preview::Grid {
                    super::preview::show(ui, (&name, 0.0), settings, look, palette);
                } else {
                    super::editor_preview::show(ui, 0.0, settings, (look, palette, skin.locale));
                }
                ui.add_space(14.0);
            }
        });
}

/// The Theme section: a tile for each mode, a radio group named by the
/// option, the one set ringed in the accent, and what System does under
/// them. Each tile draws a window in its palette: the sidebar's colour
/// round the content's, System's half one and half the other. The look's
/// control is at the section's right, where the sheet is wide enough for
/// it: false where it is not, and the control is not drawn.
fn tiles(ui: &mut Ui, settings: &Settings, skin: &Skin, actions: &mut Vec<Action>) -> bool {
    let Skin { look, palette, .. } = *skin;
    let name = skin.say(label(OptionId::Theme));
    let label_role = TextRole::UiBody;
    let line = label_role.row_height(ui.ctx(), look.faces);
    let tile = vec2(
        TILE.x + 2.0 * TILE_PAD,
        TILE_PAD + TILE.y + 6.0 + line + TILE_PAD,
    );
    let hint_line = TextRole::Secondary.row_height(ui.ctx(), look.faces);
    let height = 6.0 + tile.y + 4.0 + hint_line + 12.0 + 1.0;
    let ground = ui.painter().add(egui::Shape::Noop);
    let look_ground = ui.painter().add(egui::Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.surface);
    // The tiles in a Ui of their own, whose node is their parent in the
    // accessibility tree: a radio group with the option's name.
    let place = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 1.0));
    let group = ui.new_child(egui::UiBuilder::new().id_salt("theme").max_rect(place));
    group
        .ctx()
        .accesskit_node_builder(group.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::RadioGroup);
            node.set_label(name.as_str());
        });
    let (light, dark) = (Palette::light(), Palette::dark());
    let mut x = rect.left();
    let top = rect.top() + 6.0;
    for (mode, word) in [
        (Mode::System, msgid("System")),
        (Mode::Light, msgid("Light")),
        (Mode::Dark, msgid("Dark")),
    ] {
        let area = Rect::from_min_size(pos2(x, top), tile);
        x += tile.x + 12.0;
        let word = skin.say(word);
        let set = settings.theme.mode() == mode;
        let button = group.interact(area, group.scope_id().with(word.as_str()), Sense::click());
        button.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, set, &word));
        focus::hint(&group, &button, area, Ring::Outer { radius: 10 });
        // Tab comes round to them from the pane's last control, scrolled
        // out of view in a short window or a large scale: they come to
        // the keyboard, as a row does.
        if button.gained_focus() {
            group.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
        }
        if button.clicked() && !set {
            let choice = match mode {
                Mode::System => ThemeChoice::System,
                Mode::Light => ThemeChoice::Light,
                Mode::Dark => ThemeChoice::Dark,
            };
            actions.push(Action::SetOption(OptionValue::Theme(choice)));
        }
        let painter = group.painter();
        if set {
            let ring = Stroke::new(2.0, palette.accent);
            painter.rect_stroke(
                area,
                CornerRadius::same(10),
                ring,
                egui::StrokeKind::Outside,
            );
        }
        let window = Rect::from_min_size(area.min + vec2(TILE_PAD, TILE_PAD), TILE);
        let content = Rect::from_min_max(
            window.min + vec2(22.0, 12.0),
            pos2(window.right() - 10.0, window.bottom()),
        );
        let halves = |rect: Rect| rect.split_left_right_at_x(window.center().x);
        let parts = match mode {
            Mode::System => {
                let ((left, right), (inner_left, inner_right)) = (halves(window), halves(content));
                vec![
                    (left, light.panel),
                    (right, dark.panel),
                    (inner_left, light.window),
                    (inner_right, dark.window),
                ]
            }
            Mode::Light => vec![(window, light.panel), (content, light.window)],
            Mode::Dark => vec![(window, dark.panel), (content, dark.window)],
        };
        let window_radius = CornerRadius::same(8);
        let content_radius = CornerRadius {
            nw: 6,
            ..CornerRadius::ZERO
        };
        for (index, (part, color)) in parts.into_iter().enumerate() {
            // The window's corners are its own; the content's only at its
            // top left, as the board draws it. System's halves are cut
            // down the middle.
            let mut radius = if part.top() == window.top() {
                window_radius
            } else {
                content_radius
            };
            if mode == Mode::System {
                let left = index % 2 == 0;
                if left {
                    radius.ne = 0;
                    radius.se = 0;
                } else {
                    radius.nw = 0;
                    radius.sw = 0;
                }
            }
            painter.rect_filled(part, radius, color);
        }
        let border = Stroke::new(1.0, palette.border);
        painter.rect_stroke(window, window_radius, border, egui::StrokeKind::Inside);
        let role = if set {
            TextRole::UiBodyStrong
        } else {
            label_role
        };
        let text = Text::one(look, role, &word, palette.text).layout(group.ctx());
        text.paint_left(
            painter,
            area.center().x - text.width() / 2.0,
            window.bottom() + 6.0 + line / 2.0,
        );
    }
    let hint = theme_hint(look);
    let hint = Text::one(look, TextRole::Secondary, &skin.say(hint), palette.dim).layout(ui.ctx());
    let at = rect.left() + TILE_PAD;
    if at + hint.width() <= rect.right() {
        write(ui, at, top + tile.y + 4.0 + hint_line / 2.0, &hint);
    }
    let tiles_end = x - 12.0;
    let beside = Rect::from_min_max(pos2(tiles_end + GAP, top), pos2(rect.right(), top + tile.y));
    let drawn = look_beside(ui, beside, settings, skin, actions);
    let row = rect.with_max_y(rect.bottom() - 1.0);
    let theme_place = place.with_max_x(tiles_end);
    asked(
        ui,
        ground,
        (row, theme_place),
        OptionId::Theme,
        skin,
        actions,
    );
    // The look's own ground: the block, not the tiles beside it.
    if let Some(block) = drawn {
        let ground = block.expand2(vec2(10.0, 8.0));
        asked(
            ui,
            look_ground,
            (ground, block),
            OptionId::Look,
            skin,
            actions,
        );
    }
    drawn.is_some()
}

/// What the System tile follows, under the tiles: the OS of the look's
/// keys. Linux's classic look, macOS's with Windows' keys off Windows,
/// follows the desktop.
fn theme_hint(look: &Look) -> Msgid {
    if cfg!(target_os = "windows") {
        msgid("System follows Windows.")
    } else if look.keys == Layout::Mac {
        msgid("System follows macOS, including Auto.")
    } else {
        msgid("System follows the desktop's light or dark.")
    }
}

/// The look's control in `place`, beside the theme's tiles: its label over
/// its small print, and its segments under them, at the place's right and
/// in its middle. Where it is drawn; `None` where `place` is too narrow.
fn look_beside(
    ui: &mut Ui,
    place: Rect,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    let Skin { look, palette, .. } = *skin;
    let name = said(ui.ctx(), look, skin.locale, label(OptionId::Look));
    let name = Text::one(look, TextRole::UiBody, &name, palette.text).layout(ui.ctx());
    let description = small_print(OptionId::Look).map(|print| skin.say(print));
    let print = description.as_deref().unwrap_or_default();
    let print = Text::one(look, TextRole::Secondary, print, palette.dim).layout(ui.ctx());
    let control = vec2(CONTROLS, SEGMENT + 4.0);
    let width = name.width().max(print.width()).max(control.x).ceil();
    if width > place.width() {
        return None;
    }
    let height = name.height() + 2.0 + print.height() + 8.0 + control.y;
    let min = pos2(place.right() - width, place.center().y - height / 2.0);
    let block = Rect::from_min_size(min, vec2(width, height));
    write(ui, min.x, min.y + name.height() / 2.0, &name);
    let print_y = min.y + name.height() + 2.0;
    write(ui, min.x, print_y + print.height() / 2.0, &print);
    let at = Rect::from_min_size(pos2(min.x, print_y + print.height() + 8.0), control);
    let builder = egui::UiBuilder::new()
        .id_salt("look")
        .max_rect(at)
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    let mut child = ui.new_child(builder);
    let helper = super::helper(OptionId::Look).map(|text| skin.say(text));
    self::control(
        &mut child,
        (OptionId::Look, helper.as_deref()),
        settings,
        skin,
        actions,
    );
    Some(block)
}

/// How wide the rows' labels have it: `LABEL`, or what the widest small
/// print of `options` takes in a face that writes it wider, so that it
/// stays on one line. A sheet too narrow for that and the controls takes
/// from the labels, and the small print wraps.
pub(super) fn label_column(ui: &Ui, options: &[OptionId], skin: &Skin) -> f32 {
    let role = TextRole::Secondary;
    // Keep query history's and the language's small print, the longest,
    // wrap under their labels: the column either would make leaves the
    // other rows' hints no room.
    let widest = options
        .iter()
        .copied()
        .filter(|option| !matches!(option, OptionId::HistoryKeep | OptionId::Language))
        .filter_map(small_print)
        .map(|print| role.width(ui.ctx(), skin.look.faces, &skin.say(print)))
        .fold(LABEL, f32::max);
    let room = ui.available_width() - GAP - CONTROLS;
    widest.ceil().min(room).max(0.0)
}

/// A button after a row's control: what it says, why it cannot be pressed
/// while it cannot, and what a press does.
pub(super) struct After<'a> {
    pub(super) text: &'a str,
    pub(super) disabled: Option<&'a str>,
    pub(super) action: Action,
}

/// One option's row: its label over its small print in a column `column`
/// wide, its control and the button `after` it, and the hint that shows
/// what the value does, over a rule when it is `ruled`.
#[allow(clippy::too_many_arguments)] // one row: its place, what it shows, what it pushes
pub(super) fn row(
    ui: &mut Ui,
    option: OptionId,
    ruled: bool,
    column: f32,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
    after: Option<After<'_>>,
) {
    row_of(
        ui,
        (option, ruled, column),
        settings,
        skin,
        actions,
        (after, None),
    );
}

/// What a row says under its label where that is not its small print but
/// changes as the app runs, and the link at its end.
pub(super) struct Print<'a> {
    pub(super) text: &'a str,
    pub(super) link: Option<(&'a str, Action)>,
}

/// [`row`], with `print` under its label in place of its small print.
pub(super) fn row_with(
    ui: &mut Ui,
    place: (OptionId, bool, f32),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
    print: Print<'_>,
) {
    row_of(ui, place, settings, skin, actions, (None, Some(print)));
}

fn row_of(
    ui: &mut Ui,
    (option, ruled, column): (OptionId, bool, f32),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
    (after, shown): (Option<After<'_>>, Option<Print<'_>>),
) {
    let Skin { look, palette, .. } = *skin;
    // Wrapped in its column too: a narrow sheet takes from the labels'
    // column, and a long label would run under the control.
    let name = Text::one(
        look,
        TextRole::UiBody,
        &said(ui.ctx(), look, skin.locale, label(option)),
        palette.text,
    );
    // «Язык · Language»: the English word, dim, in any other language.
    let name = match super::language_aside_label(skin.locale) {
        Some(english) if option == OptionId::Language => {
            name.add(TextRole::UiBody, &format!(" · {english}"), palette.dim)
        }
        _ => name,
    }
    .wrap(column)
    .layout(ui.ctx());
    // A data font that is not installed is said in place of the small
    // print, where the row has the room for it.
    let print = match missing_font(option, skin) {
        Some(missing) => {
            let said = skin
                .say(super::FONT_NOT_INSTALLED)
                .replace("{name}", missing);
            Some((said, palette.warning))
        }
        None => match &shown {
            Some(shown) => Some((shown.text.to_owned(), palette.dim)),
            // That the system's language is not translated yet, where it
            // is: else the row's small print.
            None if option == OptionId::Language => Some((
                super::language_print(skin.locale, settings.language, skin.language),
                palette.dim,
            )),
            None => small_print(option).map(|print| (skin.say(print), palette.dim)),
        },
    };
    // What the row says under its label, or beside its control where it
    // says nothing under it, is what its controls are for: a screen reader
    // reads it as their description. What changes as the app runs (when
    // the last check ran) describes nothing: it is read where it stands.
    let description = print
        .as_ref()
        .filter(|_| shown.is_none())
        .map(|(print, _)| print.clone())
        .or_else(|| super::helper(option).map(|words| skin.say(words)));
    let print = print.map(|(print, color)| {
        Text::one(look, TextRole::Secondary, &print, color)
            .wrap(column)
            .layout(ui.ctx())
    });
    // The label with its small print 2 under it.
    let words = name.height() + print.as_ref().map_or(0.0, |print| 2.0 + print.height());
    let inner = words.max(control_height(option, look));
    let height = ROW_PAD + inner + ROW_PAD + 1.0;
    let ground = ui.painter().add(egui::Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if ruled {
        widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.surface);
    }
    let middle = rect.top() + ROW_PAD + inner / 2.0;
    let mut top = middle - words / 2.0;
    let mut end = None;
    for line in std::iter::once(name).chain(print) {
        write(ui, rect.left(), top + line.height() / 2.0, &line);
        end = Some(pos2(rect.left() + line.width(), top + line.height() / 2.0));
        top += line.height() + 2.0;
    }
    // The link at the end of what changes: `· Check now`.
    if let (Some(end), Some((text, action))) = (end, shown.and_then(|shown| shown.link)) {
        let role = TextRole::Secondary;
        let dot = Text::one(look, role, " · ", palette.dim).layout(ui.ctx());
        write(ui, end.x, end.y, &dot);
        let at = end.x + dot.width();
        let width = role.width(ui.ctx(), look.faces, text).ceil();
        let link = link(
            ui,
            ui.scope_id().with(("row-link", label(option))),
            pos2(at, end.y),
            width,
            text,
            palette.accent,
            skin,
        );
        if pressed(ui, &link) {
            actions.push(action);
        }
    }
    // The control and its hint, on the row's middle. Each row's controls
    // have ids of their own: two segmented controls in one `Ui` would
    // share their arrow keys.
    let place = Rect::from_min_max(
        pos2(rect.left() + column + GAP, rect.top()),
        pos2(rect.right(), rect.bottom() - 1.0),
    );
    let centred = egui::Layout::left_to_right(egui::Align::Center);
    let builder = egui::UiBuilder::new()
        .id_salt(label(option))
        .max_rect(place);
    let mut line = ui.new_child(builder.layout(centred));
    let described = description.as_deref();
    control(&mut line, (option, described), settings, skin, actions);
    if let Some(after) = after {
        line.add_space(HINT_GAP);
        let mut button = widgets::ButtonSpec::new(after.text);
        if let Some(reason) = after.disabled {
            button = button.disabled(reason);
        }
        if button
            .show(&mut line, look.control_height, look, palette)
            .clicked()
        {
            actions.push(after.action);
        }
    }
    // Tab reaches a control of a row that is scrolled out of view, where
    // its ring is cut with it: the row comes to the keyboard. Jump, not
    // animate: the next Tab may come at once.
    if keyboard_came_to(ui, place) {
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
    }
    let left = line.min_rect().right() + HINT_GAP;
    hint(ui, pos2(left, middle), rect.right(), option, settings, skin);
    let row = rect.with_max_y(rect.bottom() - 1.0);
    asked(ui, ground, (row, place), option, skin, actions);
}

/// Where `option` is the one quick open opened the window at: its row
/// (`rect`) on the selection's ground, painted under what the row drew
/// through `ground`. Once, as the window opens, the row is scrolled to the
/// middle of what shows, and the first control in `place` takes the
/// keyboard.
pub(super) fn asked(
    ui: &Ui,
    ground: egui::layers::ShapeIdx,
    (rect, place): (Rect, Rect),
    option: OptionId,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Some((asked, reveal)) = skin.asked else {
        return;
    };
    if asked != option {
        return;
    }
    let fill = egui::epaint::RectShape::filled(rect, CornerRadius::same(6), skin.palette.selection);
    ui.painter().set(ground, fill);
    if !reveal {
        return;
    }
    let center = Some(egui::Align::Center);
    ui.scroll_to_rect_animation(rect, center, egui::style::ScrollAnimation::none());
    // The keyboard comes to the sheet once it is the dialog on top: egui
    // keeps quick open's layer a frame after it closes, and a control
    // under it takes no keyboard.
    let layer = ui.layer_id();
    if ui.ctx().memory(|memory| memory.top_modal_layer()) != Some(layer) {
        ui.ctx().request_repaint();
        return;
    }
    // The controls are drawn by now: the first that takes the keyboard.
    let first = ui.ctx().viewport(|viewport| {
        let widgets = viewport.this_pass.widgets.get_layer(layer);
        widgets
            .filter(|widget| widget.enabled && widget.sense.is_focusable())
            .find(|widget| place.contains(widget.rect.center()))
            .map(|widget| widget.id)
    });
    if let Some(id) = first {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    actions.push(Action::SettingShown);
}

/// The data font the settings name, on its row, where it is no face the
/// look has: the default is drawn in its place.
fn missing_font<'a>(option: OptionId, skin: &Skin<'a>) -> Option<&'a str> {
    let plex = skin.look.faces.typeface == Typeface::Plex;
    skin.fonts
        .missing
        .filter(|_| option == OptionId::Font && plex)
}

/// Whether the keyboard came in this frame to a control in `place`, on the
/// layer `ui` draws on: the open menu's entries hang over the rows under
/// it, on a layer of their own.
pub(super) fn keyboard_came_to(ui: &Ui, place: Rect) -> bool {
    ui.memory(|memory| memory.focused())
        .and_then(|id| ui.ctx().read_response(id))
        .is_some_and(|control| {
            control.gained_focus()
                && control.layer_id == ui.layer_id()
                && place.contains(control.rect.center())
        })
}

/// How tall `option`'s control is: its row is at least as tall.
fn control_height(option: OptionId, look: &Look) -> f32 {
    match option {
        OptionId::PageSize | OptionId::Tz | OptionId::OnLaunch | OptionId::Language => {
            look.control_height
        }
        // The track has 2 over its segments and under them.
        OptionId::Timestamps | OptionId::GroupDigits => SEGMENT + 4.0,
        OptionId::Look | OptionId::RowHeight | OptionId::TableList | OptionId::EnvBar => {
            SEGMENT + 4.0
        }
        OptionId::InterfaceScale | OptionId::Font | OptionId::FontSize => look.control_height,
        OptionId::NewTab
        | OptionId::RunScope
        | OptionId::EditorKeys
        | OptionId::Indent
        | OptionId::Autocomplete
        | OptionId::Keywords
        | OptionId::Commas => SEGMENT + 4.0,
        OptionId::RowLimit | OptionId::Timeout | OptionId::HistoryKeep => look.control_height,
        OptionId::ConfirmUnsafeWrites
        | OptionId::ClosePairs
        | OptionId::LineNumbers
        | OptionId::HighlightLine
        | OptionId::Wrap => SWITCH,
        OptionId::RestoreTabs
        | OptionId::ValueTags
        | OptionId::DatePicker
        | OptionId::ProductionReadOnly
        | OptionId::ConfirmCloseEdits
        | OptionId::AgentsOn
        | OptionId::AiEnabled
        | OptionId::KeepPublishedValues
        | OptionId::AgentsNotify
        | OptionId::Zebra
        | OptionId::ColumnTypes => SWITCH,
        OptionId::LogDays | OptionId::IdleDisconnect | OptionId::UpdatesCheck => {
            look.control_height
        }
        // Settings › Changed's segments: Appearance draws tiles.
        OptionId::Theme => SEGMENT + 4.0,
        // The AI assistant's providers are tiles, drawn on their own.
        OptionId::AiProvider => 0.0,
    }
}

/// What changes `option`: a menu of the page sizes, two segments, or a
/// switch, each with `description` (the row's small print) for screen
/// readers.
pub(super) fn control(
    ui: &mut Ui,
    (option, description): (OptionId, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let name = said(ui.ctx(), look, skin.locale, label(option));
    // Two or three words of segments, picked into a value.
    let mut segmented = |words: &[Msgid], selected: usize| {
        let words: Vec<String> = words.iter().map(|word| skin.say(*word)).collect();
        segments(ui, (&name, description), &words, selected, skin)
    };
    // Most segments are words of their own: the Autocomplete segment
    // names a key and Row density's say their rows' height, below.
    if !matches!(option, OptionId::Autocomplete | OptionId::RowHeight)
        && let Some(selected) = segment_index(option, settings, look.terminal)
    {
        if let Some(picked) = segmented(segment_words(option), selected) {
            actions.push(Action::SetOption(segment_value(option, picked)));
        }
        return;
    }
    match option {
        OptionId::Autocomplete => {
            // The middle one names the key that asks for a list.
            let complete = crate::ui::keys::written(ui.ctx(), look, Command::Complete);
            let words: Vec<String> = segment_words(option)
                .iter()
                .map(|word| skin.say(*word).replace("{key}", complete.as_str()))
                .collect();
            let selected = segment_index(option, settings, look.terminal).unwrap_or(0);
            if let Some(picked) = segments(ui, (&name, description), &words, selected, skin) {
                actions.push(Action::SetOption(segment_value(option, picked)));
            }
        }
        OptionId::RowLimit => {
            let shown = sql_editor::limit_words(settings.sql_limit, look, skin.locale);
            let choices = Settings::sql_limits_with(settings.sql_limit)
                .into_iter()
                .map(|limit| {
                    let text = sql_editor::limit_words(limit, look, skin.locale);
                    (
                        text,
                        limit == settings.sql_limit,
                        OptionValue::RowLimit(limit),
                    )
                });
            choice_menu(
                ui,
                ("row-limit", &name, description),
                &shown,
                choices,
                skin,
                actions,
            );
        }
        OptionId::Timeout => {
            let words = |secs: Option<u32>| timeout_words(secs, skin);
            let current = settings.sql_timeout_secs;
            let choices = Settings::sql_timeouts_with(current)
                .into_iter()
                .map(|secs| (words(secs), secs == current, OptionValue::Timeout(secs)));
            let shown = words(current);
            choice_menu(
                ui,
                ("timeout", &name, description),
                &shown,
                choices,
                skin,
                actions,
            );
        }
        OptionId::HistoryKeep => {
            let words = |keep: u32| history_words(keep, skin);
            let current = settings.history_keep;
            let choices = Settings::history_keeps_with(current)
                .into_iter()
                .map(|keep| (words(keep), keep == current, OptionValue::HistoryKeep(keep)));
            let shown = words(current);
            choice_menu(
                ui,
                ("history", &name, description),
                &shown,
                choices,
                skin,
                actions,
            );
        }
        // On is a number on each line: as they are, or absolute where
        // they were off. A stored `relative` shows on and stays.
        OptionId::LineNumbers => {
            let numbers = settings.line_numbers_in(look.terminal);
            if widgets::toggle(ui, numbers.shown(), &name, description, palette).clicked() {
                let to = if numbers.shown() {
                    LineNumbers::Off
                } else {
                    LineNumbers::Absolute
                };
                actions.push(Action::SetOption(OptionValue::LineNumbers(Some(to))));
            }
        }
        OptionId::PageSize => {
            let written = |size: u32| crate::i18n::number(locale, u64::from(size));
            let size = written(settings.page_size);
            let dropdown = menu::Dropdown::new("page-size", &size, MENU).description(description);
            let menu = dropdown.show(ui, look, palette, |ui| {
                for size in page_sizes(settings.page_size) {
                    let chosen = size == settings.page_size;
                    // Named as the SQL editor's Limit menu names its
                    // entries: what it sets, and to what.
                    let text = written(size);
                    let entry_name = format!("{name} {text}");
                    let entry = menu::Item::choice(&text, chosen)
                        .name(&entry_name)
                        .show(ui, look, palette);
                    if entry.clicked() {
                        actions.push(Action::SetOption(OptionValue::PageSize(size)));
                        // egui closes the menu on a pointer's click; a
                        // pick by key or by a screen reader closes it here.
                        ui.close();
                    }
                }
            });
            // The row's label is beside it, not its own: named for screen
            // readers, with the size as its value.
            let value = crate::i18n::number(locale, u64::from(settings.page_size));
            menu.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, &name);
                info.current_text_value = Some(value.clone());
                info
            });
        }
        OptionId::UpdatesCheck => {
            let current = settings.update_check;
            let choices = UpdateCheck::ALL.into_iter().map(|choice| {
                (
                    super::check_text(skin.locale, choice),
                    choice == current,
                    OptionValue::UpdatesCheck(choice),
                )
            });
            let shown = super::check_text(skin.locale, current);
            choice_menu(
                ui,
                ("update-check", &name, description),
                &shown,
                choices,
                skin,
                actions,
            );
        }
        OptionId::Tz => zone_menu(ui, (&name, description), settings, skin, actions),
        OptionId::OnLaunch => launch_menu(ui, (&name, description), settings, skin, actions),
        OptionId::Language => {
            language_menu(ui, (&name, description), settings, skin, actions);
            help_translate(ui, skin);
        }
        OptionId::GroupDigits => {
            // A number as each value writes it, grouped in the language's
            // marks.
            let words = group_digits_words(skin.locale);
            let selected = usize::from(!settings.group_digits.unwrap_or_default());
            if let Some(picked) = segments(ui, (&name, description), &words, selected, skin) {
                actions.push(Action::SetOption(OptionValue::GroupDigits(Some(
                    picked == 0,
                ))));
            }
        }
        OptionId::RowHeight => {
            // Each with its rows' height in this look, as the board writes
            // them: without the rule under a row (28, 36 and 44 on macOS).
            let words: Vec<String> = segment_words(option)
                .iter()
                .zip(RowHeight::ALL)
                .map(|(word, height)| {
                    let rows = Look {
                        density: height,
                        ..*look
                    }
                    .row();
                    format!("{} · {}", skin.say(*word), rows - 1.0)
                })
                .collect();
            let selected = segment_index(option, settings, look.terminal).unwrap_or(1);
            if let Some(picked) = segments(ui, (&name, description), &words, selected, skin) {
                actions.push(Action::SetOption(segment_value(option, picked)));
            }
        }
        OptionId::InterfaceScale => scale_menu(ui, (&name, description), settings, skin, actions),
        // The face's menu where the look draws data in a face of its own
        // (macOS), then the size's. Windows draws its data in Inter, the
        // interface's face: the size's alone.
        OptionId::Font => {
            if look.faces.typeface == Typeface::Plex {
                let width =
                    (ui.available_width() - MENU_GAP - SIZE_MENU).clamp(FONT_MENU_MIN, FONT_MENU);
                font_menu(ui, (&name, width, description), settings, skin, actions);
                ui.add_space(MENU_GAP);
            }
            size_menu(ui, description, settings, skin, actions);
        }
        OptionId::FontSize => size_menu(ui, description, settings, skin, actions),
        OptionId::RestoreTabs
        | OptionId::ValueTags
        | OptionId::DatePicker
        | OptionId::ProductionReadOnly
        | OptionId::ConfirmCloseEdits
        | OptionId::AgentsOn
        | OptionId::AiEnabled
        | OptionId::KeepPublishedValues
        | OptionId::AgentsNotify
        | OptionId::Zebra
        | OptionId::ColumnTypes
        | OptionId::ConfirmUnsafeWrites
        | OptionId::ClosePairs
        | OptionId::HighlightLine
        | OptionId::Wrap => {
            let on = super::is_on(&settings.value(option));
            if widgets::toggle(ui, on, &name, description, palette).clicked()
                && let Some(flipped) = settings.flipped(option)
            {
                actions.push(Action::SetOption(flipped));
            }
        }
        OptionId::IdleDisconnect => {
            let shown = super::idle_text(skin.locale, settings.idle_disconnect);
            let dropdown = menu::Dropdown::new("idle", &shown, MENU).description(description);
            let menu = dropdown.show(ui, look, palette, |ui| {
                for choice in Idle::ALL {
                    let text = super::idle_text(skin.locale, choice);
                    let entry_name = format!("{name} {text}");
                    let entry = menu::Item::choice(&text, choice == settings.idle_disconnect)
                        .name(&entry_name)
                        .show(ui, look, palette);
                    if entry.clicked() {
                        actions.push(Action::SetOption(OptionValue::IdleDisconnect(choice)));
                        ui.close();
                    }
                }
            });
            menu.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, &name);
                info.current_text_value = Some(shown.clone());
                info
            });
        }
        OptionId::LogDays => {
            let shown = super::days(skin.locale, settings.mcp_log_days);
            let dropdown = menu::Dropdown::new("log-days", &shown, MENU).description(description);
            let menu = dropdown.show(ui, look, palette, |ui| {
                for days in log_days(settings.mcp_log_days) {
                    let text = super::days(skin.locale, days);
                    let entry_name = format!("{name} {text}");
                    let entry = menu::Item::choice(&text, days == settings.mcp_log_days)
                        .name(&entry_name)
                        .show(ui, look, palette);
                    if entry.clicked() {
                        actions.push(Action::SetOption(OptionValue::LogDays(days)));
                        ui.close();
                    }
                }
            });
            menu.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, &name);
                info.current_text_value = Some(shown.clone());
                info
            });
        }
        // The AI assistant's providers are tiles, drawn on their own.
        OptionId::AiProvider => {}
        // Drawn as segments above.
        OptionId::NewTab
        | OptionId::RunScope
        | OptionId::EditorKeys
        | OptionId::Indent
        | OptionId::Keywords
        | OptionId::Commas
        | OptionId::Timestamps
        | OptionId::TableList
        | OptionId::Look
        | OptionId::EnvBar
        | OptionId::Theme => {}
    }
}

/// The Numbers segments' words: a number grouped in the language's marks,
/// then the same number as it is.
pub(super) fn group_digits_words(locale: Locale) -> [String; 2] {
    [
        crate::i18n::numbers::group_number(locale, "1240.50").into_owned(),
        "1240.50".to_owned(),
    ]
}

/// The words of `option`'s segments, in their order: none for an option
/// drawn otherwise. Settings › Changed says a value in them too. The
/// Autocomplete segment's `{key}` is the key that asks for a list; Row
/// density's segments add their rows' height.
pub(super) fn segment_words(option: OptionId) -> &'static [Msgid] {
    match option {
        OptionId::NewTab => const { &[msgid("Read-only transaction"), msgid("Follow connection")] },
        OptionId::RunScope => const { &[msgid("Statement at cursor"), msgid("Whole tab")] },
        OptionId::EditorKeys => const { &[msgid("Standard"), msgid("Vim")] },
        OptionId::Indent => const { &[msgid("2 spaces"), msgid("4 spaces"), msgid("Tab")] },
        OptionId::Autocomplete => {
            const { &[msgid("As you type"), msgid("On {key}"), msgid("Off")] }
        }
        OptionId::Keywords => const { &[msgid("UPPERCASE"), msgid("lowercase"), msgid("Keep")] },
        OptionId::Commas => const { &[msgid("Trailing"), msgid("Leading")] },
        OptionId::Timestamps => const { &[msgid("To the second"), msgid("Full precision")] },
        OptionId::RowHeight => const { &[msgid("Compact"), msgid("Regular"), msgid("Roomy")] },
        OptionId::TableList => const { &[msgid("Grouped by prefix"), msgid("Flat")] },
        // Classic is the look of the OS: macOS's on macOS and Linux, the
        // standard look on Windows.
        OptionId::Look => const { &[msgid("Classic"), msgid("Omarchy")] },
        OptionId::EnvBar => const { &[msgid("Tint + stripe"), msgid("Stripe only")] },
        // Appearance draws Theme as tiles; Settings › Changed draws it in a
        // row, where the tiles don't fit, as their three modes.
        OptionId::Theme => const { &[msgid("System"), msgid("Light"), msgid("Dark")] },
        _ => const { &[] },
    }
}

/// Which of `option`'s segments `settings` have, in the look (the terminal
/// look where `terminal`): none for an option drawn otherwise.
pub(super) fn segment_index(
    option: OptionId,
    settings: &Settings,
    terminal: bool,
) -> Option<usize> {
    let or_first = |found: Option<usize>| found.unwrap_or(0);
    Some(match option {
        OptionId::NewTab => usize::from(settings.new_tab == NewTab::Connection),
        OptionId::RunScope => usize::from(settings.run_scope == RunScope::All),
        OptionId::EditorKeys => usize::from(settings.editor_keys_in(terminal) == EditorKeys::Vim),
        OptionId::Indent => or_first(
            Indent::ALL
                .iter()
                .position(|indent| *indent == settings.indent),
        ),
        OptionId::Autocomplete => or_first(
            Autocomplete::ALL
                .iter()
                .position(|choice| *choice == settings.autocomplete),
        ),
        OptionId::Keywords => {
            let case = settings.keywords_in(terminal);
            or_first(KeywordCase::ALL.iter().position(|choice| *choice == case))
        }
        OptionId::Commas => usize::from(settings.commas == Commas::Leading),
        OptionId::Timestamps => usize::from(settings.timestamps == Timestamps::Full),
        OptionId::RowHeight => RowHeight::ALL
            .iter()
            .position(|height| *height == settings.row_height)
            .unwrap_or(1),
        OptionId::TableList => usize::from(settings.table_list.flat()),
        OptionId::Look => usize::from(settings.look.is_some_and(LookChoice::terminal)),
        OptionId::EnvBar => usize::from(settings.env_bar == EnvBar::Label),
        OptionId::Theme => match settings.theme.mode() {
            Mode::System => 0,
            Mode::Light => 1,
            Mode::Dark => 2,
        },
        _ => return None,
    })
}

/// What picking `option`'s segment at `index` sets.
pub(super) fn segment_value(option: OptionId, index: usize) -> OptionValue {
    let second = index == 1;
    match option {
        OptionId::NewTab => OptionValue::NewTab([NewTab::ReadOnly, NewTab::Connection][index]),
        OptionId::RunScope => OptionValue::RunScope([RunScope::Statement, RunScope::All][index]),
        OptionId::EditorKeys => {
            OptionValue::EditorKeys(Some([EditorKeys::Standard, EditorKeys::Vim][index]))
        }
        OptionId::Indent => OptionValue::Indent(Indent::ALL[index]),
        OptionId::Autocomplete => OptionValue::Autocomplete(Autocomplete::ALL[index]),
        OptionId::Keywords => OptionValue::Keywords(Some(KeywordCase::ALL[index])),
        OptionId::Commas => OptionValue::Commas([Commas::Trailing, Commas::Leading][index]),
        OptionId::Timestamps => {
            OptionValue::Timestamps([Timestamps::Second, Timestamps::Full][index])
        }
        OptionId::RowHeight => OptionValue::RowHeight(RowHeight::ALL[index]),
        OptionId::TableList => OptionValue::TableList(TableList::of(second)),
        OptionId::Look => {
            OptionValue::Look(Some([LookChoice::Classic, LookChoice::Omarchy][index]))
        }
        OptionId::EnvBar => OptionValue::EnvBar([EnvBar::Tint, EnvBar::Label][index]),
        OptionId::Theme => {
            OptionValue::Theme([ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark][index])
        }
        _ => unreachable!("{option:?} has no segments"),
    }
}

/// What a reset of Keep query history that keeps fewer loses: the line
/// under its question.
pub(super) const SHORTEN_LOSS: Msgid = msgid("The older ones are deleted for good.");

/// The answer that goes ahead, where Keep query history would keep fewer:
/// what was pressed.
fn shorten_yes(undo: bool) -> Msgid {
    if undo { msgid("Undo") } else { msgid("Reset") }
}

/// Settings › Changed's question before a reset of Keep query history, or
/// its Undo, that keeps `keep` statements, fewer than now.
pub(super) fn shorten_question(look: &Look, locale: Locale, keep: u32) -> String {
    look.label(&ngettext(
        locale,
        "Keep only the last {n} query of each connection?",
        "Keep only the last {n} queries of each connection?",
        keep,
    ))
    .replace("{n}", &crate::i18n::number(locale, u64::from(keep)))
}

/// How much query history is kept, as its menu writes it.
pub(super) fn history_words(keep: u32, skin: &Skin) -> String {
    match keep {
        0 => skin.say(msgid("Don't keep")),
        keep => skin
            .look
            .label(&ngettext(
                skin.locale,
                "Last {n} query",
                "Last {n} queries",
                keep,
            ))
            .replace("{n}", &crate::i18n::number(skin.locale, u64::from(keep))),
    }
}

/// A query's timeout, as its menu writes it.
pub(super) fn timeout_words(secs: Option<u32>, skin: &Skin) -> String {
    match secs {
        Some(secs) => sql_editor::time_words(secs, false, skin.locale),
        None => skin.say(msgid("Off")),
    }
}

/// An interface scale as its menu's button writes it: `125% · 16 px text`.
pub(super) fn scale_words(scale: UiScale, skin: &Skin) -> String {
    let pixels = skin
        .say(msgid("{px} px text"))
        .replace("{px}", &scale.text_px().to_string());
    format!("{}% · {pixels}", scale.percent())
}

/// The data font's size as its menu writes it: `13 pt`.
pub(super) fn size_words(size: crate::settings::FontSize) -> String {
    format!("{} pt", size.text())
}

/// The data font's menu: the bundled faces, then the installed monospace
/// families. An installed font reads as the settings name it, drawn or on
/// its way; a name that nothing draws reads as the default drawn in its
/// place, which the row's small print says.
fn font_menu(
    ui: &mut Ui,
    (name, width, description): (&str, f32, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let named = DataFace::of(settings.font.as_deref());
    let installed = named.err().filter(|_| skin.fonts.missing.is_none());
    let bundled = named.unwrap_or_default();
    let shown = installed.or(bundled.name()).unwrap_or_default();
    let dropdown = menu::Dropdown::new("data-font", shown, width).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        let mut pick = |ui: &mut Ui, text: &str, current: bool, font: Option<String>| {
            let entry_name = format!("{name} {text}");
            let entry = menu::Item::choice(text, current)
                .name(&entry_name)
                .show(ui, look, palette);
            if entry.clicked() {
                actions.push(Action::SetOption(OptionValue::Font(font)));
                ui.close();
            }
        };
        for face in DataFace::BUNDLED {
            let text = face.name().unwrap_or_default();
            // The default is no value: the file leaves it out.
            let font = (face != DataFace::default()).then(|| text.to_owned());
            pick(ui, text, installed.is_none() && face == bundled, font);
        }
        if !skin.fonts.installed.is_empty() {
            menu::heading(ui, &skin.say(msgid("Installed")), look, palette);
        }
        for family in skin.fonts.installed {
            let current = installed.is_some_and(|name| name.eq_ignore_ascii_case(family));
            pick(ui, family, current, Some(family.clone()));
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(shown.to_owned());
        info
    });
}

/// The data font's control on Settings › Changed, which lists the size as
/// a row of its own: the face's menu alone.
pub(super) fn face_control(
    ui: &mut Ui,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let name = said(ui.ctx(), skin.look, skin.locale, label(OptionId::Font));
    let width = ui.available_width().clamp(FONT_MENU_MIN, FONT_MENU);
    font_menu(ui, (&name, width, None), settings, skin, actions);
}

/// The interface scale: a menu of every scale, each with the size of the
/// body text it comes to (`125% · 16 px text`), read out in words (`125
/// percent, 16 pixel text`).
fn scale_menu(
    ui: &mut Ui,
    (name, description): (&str, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let percent = |scale: UiScale| format!("{}%", scale.percent());
    let pixels = |scale: UiScale| {
        skin.say(msgid("{px} px text"))
            .replace("{px}", &scale.text_px().to_string())
    };
    let spoken = |scale: UiScale| {
        skin.say(msgid("{percent} percent, {px} pixel text"))
            .replace("{percent}", &scale.percent().to_string())
            .replace("{px}", &scale.text_px().to_string())
    };
    let current = settings.ui_scale;
    let shown = scale_words(current, skin);
    let dropdown =
        menu::Dropdown::new("interface-scale", &shown, SCALE_MENU).description(description);
    let default = skin.say(msgid("default"));
    let menu = dropdown.show(ui, look, palette, |ui| {
        for scale in UiScale::ALL {
            let (text, note, entry_name) = (percent(scale), pixels(scale), spoken(scale));
            let mut entry = menu::Item::choice(&text, scale == current)
                .note(&note)
                .name(&entry_name);
            if scale == UiScale::DEFAULT {
                entry = entry.detail(&default);
            }
            if entry.show(ui, look, palette).clicked() {
                actions.push(Action::SetOption(OptionValue::InterfaceScale(scale)));
                ui.close();
            }
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(spoken(current));
        info
    });
}

/// The data's size: a menu of every size macOS and Windows draw, by half
/// points.
fn size_menu(
    ui: &mut Ui,
    description: Option<&str>,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let name = skin.say(label(OptionId::FontSize));
    let points = size_words;
    let drawn = settings.font_size_in(false);
    let shown = points(drawn);
    let dropdown =
        menu::Dropdown::new("data-font-size", &shown, SIZE_MENU).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        for size in FontSizes::of(false).all() {
            let text = points(size);
            let entry_name = format!("{name} {text}");
            let entry = menu::Item::choice(&text, size == drawn)
                .name(&entry_name)
                .show(ui, look, palette);
            if entry.clicked() {
                actions.push(Action::SetOption(OptionValue::FontSize(Some(size))));
                ui.close();
            }
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, &name);
        info.current_text_value = Some(shown.clone());
        info
    });
}

/// The days the log's menu offers: the list, with the days in use in their
/// place when the file set others.
fn log_days(current: u32) -> Vec<u32> {
    let mut days = Settings::LOG_DAYS.to_vec();
    if !days.contains(&current) {
        days.push(current);
        days.sort_unstable();
    }
    days
}

/// A segmented control of `words` for the option called `option`, the one
/// at `selected` chosen: a radio group named by the option and described
/// by `description`. Returns the index of a segment picked this frame.
/// The segments are of one width: the widest word's, with 10 at each side.
fn segments(
    ui: &mut Ui,
    (option, description): (&str, Option<&str>),
    words: &[String],
    selected: usize,
    skin: &Skin,
) -> Option<usize> {
    let Skin { look, palette, .. } = *skin;
    // The role `widgets::segmented` writes its words in.
    let role = TextRole::FieldLabel;
    let widest = words
        .iter()
        .map(|word| role.width(ui.ctx(), look.faces, word))
        .fold(0.0, f32::max);
    let size = vec2((widest + 20.0).ceil(), SEGMENT);
    // The row's label is beside the control, not a segment's own: each is
    // named by the option and its own word, as the terminal look's
    // choices are.
    let names: Vec<String> = words
        .iter()
        .map(|word| format!("{option}: {word}"))
        .collect();
    let parts: Vec<Segment> = words
        .iter()
        .zip(&names)
        .map(|(text, name)| Segment::Named { text, name })
        .collect();
    let group = widgets::Group {
        name: option,
        description,
    };
    widgets::segmented(ui, &parts, selected, size, Some(group), look, palette)
}

/// The sizes the menu offers: the list, with the size in use in its place
/// when the file set one that is not in it.
fn page_sizes(current: u32) -> Vec<u32> {
    let mut sizes = Settings::PAGE_SIZES.to_vec();
    if !sizes.contains(&current) {
        sizes.push(current);
        sizes.sort_unstable();
    }
    sizes
}

/// What a launch opens: the last session, Connections, or a saved
/// connection, each with where it points beside its name.
fn launch_menu(
    ui: &mut Ui,
    (name, description): (&str, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let shown = super::launch_text(skin.locale, &settings.on_launch, skin.connections);
    // Closed, the menu tells two connections of one name apart by where
    // each points, as the open one does.
    let place = match &settings.on_launch {
        Launch::Connection { id, .. } => skin
            .connections
            .iter()
            .find(|saved| saved.id == *id)
            .map(super::place)
            .filter(|place| !place.is_empty()),
        Launch::Restore | Launch::Connections => None,
    };
    let value = match place {
        Some(place) => format!("{shown}, {place}"),
        None => shown.clone(),
    };
    let dropdown = menu::Dropdown::new("launch", &shown, ZONE_MENU).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        for launch in super::launch_choices(skin.connections) {
            let text = super::launch_text(skin.locale, &launch, skin.connections);
            let place = match &launch {
                Launch::Connection { id, .. } => skin
                    .connections
                    .iter()
                    .find(|saved| saved.id == *id)
                    .map(super::place)
                    .unwrap_or_default(),
                Launch::Restore | Launch::Connections => String::new(),
            };
            let entry_name = format!("{name} {text} {place}");
            let mut entry =
                menu::Item::choice(&text, launch == settings.on_launch).name(entry_name.trim_end());
            if !place.is_empty() {
                entry = entry.detail(&place);
            }
            if entry.show(ui, look, palette).clicked() {
                actions.push(Action::SetOption(OptionValue::OnLaunch(launch)));
                ui.close();
            }
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(value.clone());
        info
    });
}

/// The language's menu: System where the system's first language has a
/// catalog, then each language in its own name, with its name in the
/// window's language beside it.
fn language_menu(
    ui: &mut Ui,
    (name, description): (&str, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let system = skin.language;
    let shown = super::language_text(skin.locale, settings.language, system);
    let current = settings.language.shown(system);
    let dropdown = menu::Dropdown::new("language", &shown, ZONE_MENU).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        for language in crate::settings::Language::choices(system) {
            let text = super::language_text(skin.locale, language, system);
            let aside = match language {
                crate::settings::Language::System => None,
                crate::settings::Language::Fixed(locale) => {
                    super::language_aside(skin.locale, locale)
                }
            };
            let entry_name = format!("{name} {text}");
            let mut entry = menu::Item::choice(&text, language == current).name(&entry_name);
            if let Some(aside) = &aside {
                entry = entry.detail(aside);
            }
            if entry.show(ui, look, palette).clicked() {
                actions.push(Action::SetOption(OptionValue::Language(language)));
                ui.close();
            }
            // System stands apart from the languages.
            if language == crate::settings::Language::System {
                menu::separator(ui, palette);
            }
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(shown.clone());
        info
    });
}

/// "Help translate" after the language's menu: the contributor guide, in
/// the browser.
fn help_translate(ui: &mut Ui, skin: &Skin) {
    let Skin { palette, look, .. } = *skin;
    let text = super::language_words(skin.locale)[2].clone();
    let role = TextRole::Secondary;
    let width = role.width(ui.ctx(), look.faces, &text).ceil();
    // A sheet too narrow for it leaves it out rather than past the row's
    // end, where it would be cut and could not be clicked.
    if ui.available_width() < HINT_GAP + width {
        return;
    }
    ui.add_space(HINT_GAP);
    let (place, _) = ui.allocate_exact_size(vec2(width, LINK), Sense::hover());
    let link = link(
        ui,
        ui.scope_id().with("help-translate"),
        place.left_center(),
        width,
        &text,
        palette.accent,
        skin,
    );
    if pressed(ui, &link) {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(super::TRANSLATING));
    }
}

/// The zone's menu: the computer's zone and UTC, then every zone of the
/// database, which a search field over them narrows. What was typed there
/// is the field's own, kept in egui's memory while the menu is open.
fn zone_menu(
    ui: &mut Ui,
    (name, description): (&str, Option<&str>),
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let shown = zone_text(skin.locale, &settings.tz, skin.system);
    let search_id = ui.scope_id().with("zone-search");
    let dropdown = menu::Dropdown::new("zone", &shown, ZONE_MENU).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        let mut pick = |ui: &mut Ui, zone: Zone| {
            let text = zone_text(skin.locale, &zone, skin.system);
            let entry_name = format!("{name} {text}");
            let entry = menu::Item::choice(&text, zone == settings.tz)
                .name(&entry_name)
                .show(ui, look, palette);
            if entry.clicked() {
                actions.push(Action::SetOption(OptionValue::Tz(zone)));
                ui.close();
            }
        };
        pick(ui, Zone::System);
        pick(ui, Zone::Utc);
        let mut typed: String = ui.data(|data| data.get_temp(search_id)).unwrap_or_default();
        let search = skin.say(msgid("Search zones"));
        let field = widgets::search_field(ui, &mut typed, &search, look);
        widgets::add_search(ui, field, look)
            .widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &search));
        ui.data_mut(|data| data.insert_temp(search_id, typed.clone()));
        let typed = typed.to_lowercase();
        egui::ScrollArea::vertical()
            .max_height(ZONE_LIST)
            .show(ui, |ui| {
                for zone in skin
                    .zones
                    .iter()
                    .filter(|zone| typed.is_empty() || zone.to_lowercase().contains(&typed))
                {
                    pick(ui, Zone::Named(zone.clone()));
                }
            });
    });
    if menu.inner.is_none() {
        // Closed: the next opening starts from every zone.
        ui.data_mut(|data| data.remove::<String>(search_id));
    }
    // The row's label is beside it, not its own: named for screen readers,
    // with the zone as its value.
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(shown.clone());
        info
    });
}

/// What the row says after `option`'s control, from `at` on its middle: a
/// sample of what the value does, or what it does not do. Whole or left
/// out: a hint that does not end before `right` tells nothing cut short.
fn hint(ui: &Ui, at: egui::Pos2, right: f32, option: OptionId, settings: &Settings, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let text = match option {
        OptionId::PageSize | OptionId::Tz | OptionId::Language => return,
        OptionId::Timestamps => Text::one(
            look,
            TextRole::MonoSecondary,
            sample_timestamp(settings.timestamps),
            palette.dim,
        ),
        OptionId::GroupDigits => Text::one(
            look,
            TextRole::Secondary,
            &skin.say(msgid("Grouping is display only; copy gives the raw value")),
            palette.dim,
        ),
        OptionId::ValueTags => return tags(ui, at, right, settings.value_tags, skin),
        // The keys that step it, from the keymap: `⌘= larger · ⌘- smaller
        // · ⌘0 back to 100%`. Windows's longer keys leave no room for the
        // words: the keys alone, `Ctrl+= / Ctrl+- / Ctrl+0`.
        OptionId::InterfaceScale => {
            let key = |command| crate::ui::keys::written(ui.ctx(), look, command);
            let [larger, smaller, actual] = [
                Command::LargerText,
                Command::SmallerText,
                Command::DefaultTextSize,
            ]
            .map(|command| key(command).as_str().to_owned());
            let said = format!(
                "{larger} {} · {smaller} {} · {actual} {}",
                skin.say(msgid("larger")),
                skin.say(msgid("smaller")),
                skin.say(msgid("back to 100%"))
            );
            let said = Text::one(look, TextRole::Secondary, &said, palette.dim).layout(ui.ctx());
            if at.x + said.width() <= right {
                return write(ui, at.x, at.y, &said);
            }
            let keys = format!("{larger} / {smaller} / {actual}");
            Text::one(look, TextRole::Secondary, &keys, palette.dim)
        }
        OptionId::RunScope => Text::one(
            look,
            TextRole::Secondary,
            &skin.say(msgid("A selection always wins")),
            palette.dim,
        ),
        // The other two choices.
        OptionId::UpdatesCheck => {
            let others = match settings.update_check {
                UpdateCheck::Daily => msgid("Or: every week · only when I ask"),
                UpdateCheck::Weekly => msgid("Or: every day · only when I ask"),
                UpdateCheck::Never => msgid("Or: every day · every week"),
            };
            Text::one(look, TextRole::Secondary, &skin.say(others), palette.dim)
        }
        // What the Appearance pane's rows say is their small print, and its
        // tiles have their own line.
        OptionId::Look
        | OptionId::Theme
        | OptionId::OnLaunch
        | OptionId::RestoreTabs
        | OptionId::ProductionReadOnly
        | OptionId::ConfirmCloseEdits
        | OptionId::DatePicker
        | OptionId::IdleDisconnect
        | OptionId::AgentsOn
        | OptionId::LogDays
        | OptionId::KeepPublishedValues
        | OptionId::AgentsNotify
        | OptionId::Font
        | OptionId::FontSize
        | OptionId::RowHeight
        | OptionId::Zebra
        | OptionId::ColumnTypes
        | OptionId::TableList
        | OptionId::EnvBar
        | OptionId::NewTab
        | OptionId::RowLimit
        | OptionId::Timeout
        | OptionId::ConfirmUnsafeWrites
        | OptionId::EditorKeys
        | OptionId::Indent
        | OptionId::Autocomplete
        | OptionId::ClosePairs
        | OptionId::LineNumbers
        | OptionId::HighlightLine
        | OptionId::Wrap
        | OptionId::Keywords
        | OptionId::Commas
        | OptionId::HistoryKeep
        | OptionId::AiEnabled
        | OptionId::AiProvider => return,
    };
    let text = text.layout(ui.ctx());
    if at.x + text.width() <= right {
        write(ui, at.x, at.y, &text);
    }
}

/// A menu of `choices` (what each says, whether it is the one set, and the
/// value it sets) named `name`, `shown` closed, with `description` for
/// screen readers. `id` tells it from the pane's other menus.
fn choice_menu(
    ui: &mut Ui,
    (id, name, description): (&str, &str, Option<&str>),
    shown: &str,
    choices: impl Iterator<Item = (String, bool, OptionValue)>,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let choices: Vec<(String, bool, OptionValue)> = choices.collect();
    // As wide as its widest choice needs, past its own 120: `Last 1,000
    // queries` was cut short. The field's insets, its mark and the gap
    // before it are what the words leave.
    let role = widgets::body(look);
    let widest = choices
        .iter()
        .map(|(text, _, _)| role.width(ui.ctx(), look.faces, text))
        .fold(0.0, f32::max);
    let width = MENU.max((widest + MENU_CHROME).ceil());
    let dropdown = menu::Dropdown::new(id, shown, width).description(description);
    let menu = dropdown.show(ui, look, palette, |ui| {
        for (text, chosen, value) in choices {
            let entry_name = format!("{name} {text}");
            let entry = menu::Item::choice(&text, chosen)
                .name(&entry_name)
                .show(ui, look, palette);
            if entry.clicked() {
                actions.push(Action::SetOption(value));
                // egui closes the menu on a pointer's click; a pick by key
                // or by a screen reader closes it here.
                ui.close();
            }
        }
    });
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(shown.to_owned());
        info
    });
}

/// Paints `text` from `x` on, centred on `y`, and names it for screen
/// readers.
pub(super) fn write(ui: &Ui, x: f32, y: f32, text: &Laid) {
    text.paint_left(ui.painter(), x, y);
    let place = Rect::from_min_size(pos2(x, y - text.height() / 2.0), text.size());
    widgets::announce(ui, place, text.galley.text());
}

/// Two values as a grid shows them: tags in the first two slots' colours,
/// or plain while tags are off. They are values of a column, not words: no
/// language has others.
fn tags(ui: &Ui, at: egui::Pos2, right: f32, on: bool, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let role = TextRole::ValueTag;
    // A tag has 6 at each side of its value and 2 over and under it.
    let pad = if on { 6.0 } else { 0.0 };
    let height = role.row_height(ui.ctx(), look.faces) + 4.0;
    let values = ["print", "ebook"];
    let widths = values.map(|value| role.width(ui.ctx(), look.faces, value) + 2.0 * pad);
    if at.x + widths[0] + 6.0 + widths[1] > right {
        return;
    }
    let mut left = at.x;
    for (slot, (value, width)) in values.into_iter().zip(widths).enumerate() {
        let color = if on {
            let (color, fill) = slot_colors(slot, look, palette);
            let tag = Rect::from_min_size(pos2(left, at.y - height / 2.0), vec2(width, height));
            if let Some(fill) = fill {
                ui.painter().rect_filled(tag, CornerRadius::same(4), fill);
            }
            color
        } else {
            palette.dim
        };
        widgets::paint_label(ui, left + pad, at.y, Text::one(look, role, value, color));
        left += width + 6.0;
    }
}

/// What the link that shows the file in the file manager says: the words
/// of the system the app was built for, as the program it starts is that
/// system's. English.
fn reveal_words() -> Msgid {
    if cfg!(target_os = "macos") {
        msgid("Reveal in Finder")
    } else if cfg!(windows) {
        msgid("Show in Explorer")
    } else {
        msgid("Show in folder")
    }
}

/// What the footer says while the app ignores `count` lines of the file,
/// wrapped at `width`.
fn ignored_lines(ui: &Ui, ignored: &[usize], width: f32, skin: &Skin) -> Option<Laid> {
    let count = ignored.len();
    if count == 0 {
        return None;
    }
    let said = ngettext(
        skin.locale,
        "{n} line in the file could not be read and was ignored: {lines}",
        "{n} lines in the file could not be read and were ignored: {lines}",
        count,
    );
    let said = said
        .replace("{n}", &crate::i18n::number(skin.locale, count))
        .replace("{lines}", &line_numbers(skin.locale, ignored));
    let text = Text::one(skin.look, TextRole::Secondary, &said, skin.palette.warning);
    Some(text.wrap(width).layout(ui.ctx()))
}

/// The numbers of the lines that were ignored, as the footer names them:
/// the first ten, and how many more.
fn line_numbers(locale: crate::i18n::Locale, ignored: &[usize]) -> String {
    const NAMED: usize = 10;
    let mut numbers: Vec<String> = ignored
        .iter()
        .take(NAMED)
        .map(ToString::to_string)
        .collect();
    if ignored.len() > NAMED {
        numbers.push("…".to_owned());
    }
    ngettext(locale, "line {lines}", "lines {lines}", ignored.len())
        .replace("{lines}", &numbers.join(", "))
}

/// How tall the footer is: its rule, and its line between its padding,
/// with what it says of `ignored` lines over that.
fn footer_height(ui: &Ui, ignored: Option<&Laid>, skin: &Skin) -> f32 {
    let line = TextRole::Secondary.row_height(ui.ctx(), skin.look.faces);
    let ignored = ignored.map_or(0.0, |ignored| ignored.height() + WARNING_GAP);
    (1.0 + FOOT_PAD + ignored + line + FOOT_PAD).ceil()
}

/// What Reset to defaults asks on `pane`. English.
fn reset_question(pane: SettingsPane) -> Msgid {
    match pane {
        SettingsPane::General => msgid("Reset all General settings to their defaults?"),
        SettingsPane::Editor => msgid("Reset all Editor settings to their defaults?"),
        SettingsPane::Changed
        | SettingsPane::Appearance
        | SettingsPane::Keyboard
        | SettingsPane::Assistant
        | SettingsPane::Agents
        | SettingsPane::Updates => msgid("Reset every option on this tab?"),
    }
}

/// The gap between Settings › Changed's question and the line under it.
const HELD_GAP: f32 = 4.0;

/// What Settings › Changed asks in the footer, where it asks: the
/// question, its two answers, and what the line under it says, in its
/// colour.
struct ChangedAsks {
    question: String,
    yes: String,
    no: String,
    under: String,
    color: egui::Color32,
}

/// Reset all…'s question, with what it leaves under it, dim; or, before a
/// reset of Keep query history deletes older statements, that question,
/// with what is lost under it.
fn changed_asks(dialog: &SettingsDialog, answers: &Asked, skin: &Skin) -> Option<ChangedAsks> {
    if dialog.pane != SettingsPane::Changed {
        return None;
    }
    let no = skin.say(msgid("Cancel"));
    if dialog.resetting {
        let (question, yes, held) = changed_question(&answers.changed, skin);
        let (under, color) = (held.join(" "), skin.palette.dim);
        return Some(ChangedAsks {
            question,
            yes,
            no,
            under,
            color,
        });
    }
    match dialog.history_question? {
        crate::model::HistoryQuestion::Shorten { keep, undo } => Some(ChangedAsks {
            question: shorten_question(skin.look, skin.locale, keep),
            yes: skin.say(shorten_yes(undo)),
            no,
            under: skin.say(SHORTEN_LOSS),
            color: skin.palette.text,
        }),
        // An Undo back to Don't keep asks as its control does, and wraps
        // as the others here do where it does not fit beside its answers.
        crate::model::HistoryQuestion::Forget => Some(ChangedAsks {
            question: skin.say(FORGET_QUESTION),
            yes: skin.say(msgid("Delete")),
            no: skin.say(msgid("Keep")),
            under: String::new(),
            color: skin.palette.dim,
        }),
        // Clear history… is the Editor pane's alone.
        crate::model::HistoryQuestion::ClearAll => None,
    }
}

/// What Don't keep asks of what the history kept.
const FORGET_QUESTION: Msgid =
    msgid("History is off. Delete the statements it kept on this computer?");

/// The line under Settings › Changed's question, where it has one: where
/// it starts, and its words, wrapped to what is left of the footer's
/// `across`. Where the question and its answers fit side by side it
/// starts under the question's first word. Where they do not, the
/// question is in it too, from the footer's left, and its answers stand
/// alone above it.
struct Under {
    start: f32,
    laid: Laid,
    whole: bool,
}

fn under_line(ui: &Ui, asks: &ChangedAsks, across: egui::Rangef, skin: &Skin) -> Option<Under> {
    let role = TextRole::Secondary;
    let width = |text: &str| role.width(ui.ctx(), skin.look.faces, text).ceil();
    let row = width(&asks.question) + width(&asks.yes) + width(&asks.no) + 2.0 * FOOT_GAP;
    let whole = row > across.span();
    let (start, words, color) = if whole {
        let words = [asks.question.as_str(), asks.under.as_str()].join(" ");
        (across.min, words.trim_end().to_owned(), skin.palette.text)
    } else if asks.under.is_empty() {
        return None;
    } else {
        (across.max - row, asks.under.clone(), asks.color)
    };
    let text = Text::one(skin.look, role, &words, color);
    let laid = text.wrap(across.max - start).layout(ui.ctx());
    Some(Under { start, laid, whole })
}

/// The footer, in `rect` under the content: where the settings file is
/// and, at the right, what can be done with it. While the pane shown asks
/// it, the question Reset to defaults asks stands where those links were,
/// over what Settings › Changed's leaves where it leaves any. `laid` is
/// what it says of ignored lines, and that line under the question.
fn footer(
    ui: &Ui,
    rect: Rect,
    dialog: &SettingsDialog,
    answers: &Asked,
    (ignored, held): (Option<&Laid>, Option<&Under>),
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let asking = dialog.resetting.then_some(dialog.pane);
    let role = TextRole::Secondary;
    // The sheet's own corner, inside its border.
    let corners = CornerRadius {
        se: look.dialog_radius.saturating_sub(1),
        ..CornerRadius::ZERO
    };
    ui.painter().rect_filled(rect, corners, palette.panel);
    widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
    let (left, right) = (rect.left() + SIDE, rect.right() - SIDE);
    let mut top = rect.top() + 1.0 + FOOT_PAD;
    if let Some(ignored) = ignored {
        write(ui, left, top + ignored.middle(), ignored);
        top += ignored.height() + WARNING_GAP;
    }
    let line = role.row_height(ui.ctx(), look.faces);
    let middle = top + line / 2.0;
    if let Some(under) = held {
        let laid = &under.laid;
        write(ui, under.start, top + line + HELD_GAP + laid.middle(), laid);
    }

    // Whether the question stood here in the frame before and is answered
    // now. Noted in every frame that asks, and read once.
    let asked = ui.scope_id().with("asked");
    let now = ui.ctx().cumulative_frame_nr();
    let answered = if asking.is_some() {
        ui.data_mut(|data| data.insert_temp(asked, now));
        false
    } else {
        ui.data_mut(|data| data.remove_temp::<u64>(asked)) == Some(now.saturating_sub(1))
    };

    // The history's question, where Settings › Editor asks one, and the
    // pane shown.
    let (question, shown_pane) = (dialog.history_question, dialog.pane);
    if shown_pane == SettingsPane::Keyboard {
        keyboard_footer(
            ui,
            (left, right, middle),
            dialog,
            answers.keymap,
            skin,
            actions,
        );
        return;
    }
    // Where else a check is asked for: the menu bar's item, on macOS.
    if shown_pane == SettingsPane::Updates && cfg!(target_os = "macos") && asking.is_none() {
        let said = skin.say(msgid("Also in the menu: Tabletist › Check for Updates…"));
        let text = Text::one(look, role, &said, palette.secondary).layout(ui.ctx());
        write(ui, right - text.width(), middle, &text);
        return;
    }
    // The right side first: what it leaves is the path's. Each part is
    // what it says, in its colour, and what a press does where it is a
    // link.
    let parts: Vec<(String, egui::Color32, Option<Action>)> = if let Some(pane) = asking {
        // What Settings › Changed's leaves is the line under it.
        let (asks, yes) = match pane {
            SettingsPane::Changed => {
                let (question, yes, _) = changed_question(&answers.changed, skin);
                (question, yes)
            }
            _ => (skin.say(reset_question(pane)), skin.say(msgid("Reset"))),
        };
        let mut parts = vec![(asks, palette.text, None)];
        parts.push((
            yes,
            palette.danger,
            Some(Action::ConfirmResetSettings(true)),
        ));
        parts.push((
            skin.say(msgid("Cancel")),
            palette.accent,
            Some(Action::ConfirmResetSettings(false)),
        ));
        if held.is_some_and(|under| under.whole) {
            parts.retain(|(_, _, linked)| linked.is_some());
        }
        parts
    } else if let Some(question) = question {
        let (asks, yes, no) = match question {
            crate::model::HistoryQuestion::ClearAll => (
                skin.say(msgid(
                    "Clear the history of every connection? This can't be undone. It holds the values typed into grid saves.",
                )),
                msgid("Clear history"),
                msgid("Keep"),
            ),
            crate::model::HistoryQuestion::Forget => (
                skin.say(FORGET_QUESTION),
                msgid("Delete"),
                msgid("Keep"),
            ),
            crate::model::HistoryQuestion::Shorten { keep, undo } => (
                shorten_question(skin.look, skin.locale, keep),
                shorten_yes(undo),
                msgid("Cancel"),
            ),
        };
        let mut parts = vec![
            (asks, palette.text, None),
            (
                skin.say(yes),
                palette.danger,
                Some(Action::AnswerHistoryQuestion(true)),
            ),
            (
                skin.say(no),
                palette.accent,
                Some(Action::AnswerHistoryQuestion(false)),
            ),
        ];
        // Too narrow for the question beside its answers: it is the line
        // under them.
        if held.is_some_and(|under| under.whole) {
            parts.retain(|(_, _, linked)| linked.is_some());
        }
        parts
    } else {
        let mut links = vec![
            (
                skin.say(reveal_words()),
                palette.accent,
                Some(Action::RevealSettingsFile),
            ),
            (
                skin.say(msgid("Export…")),
                palette.accent,
                Some(Action::ExportSettings),
            ),
        ];
        // Every connection's history, from the pane that keeps it.
        if shown_pane == SettingsPane::Editor {
            links.push((
                skin.say(msgid("Clear history…")),
                palette.danger,
                Some(Action::ClearAllHistory),
            ));
        }
        // Settings › Changed has Reset all… over its rows in its place.
        if shown_pane != SettingsPane::Changed {
            links.push((
                skin.say(msgid("Reset to defaults")),
                palette.danger,
                Some(Action::ResetSettings),
            ));
        }
        links
    };
    let widths: Vec<f32> = parts
        .iter()
        .map(|(text, _, _)| role.width(ui.ctx(), look.faces, text).ceil())
        .collect();
    let taken = widths.iter().sum::<f32>() + FOOT_GAP * (parts.len() - 1) as f32;
    let first = right - taken;
    let mut x = first;
    let count = parts.len();
    for (index, ((text, color, linked), width)) in parts.into_iter().zip(widths).enumerate() {
        match linked {
            None => {
                widgets::paint_label(ui, x, middle, Text::one(look, role, &text, color));
            }
            Some(action) => {
                // Known by its place from the right, which Reset to
                // defaults shares with Cancel: the keyboard that asked is
                // on the answer that changes nothing. Reset has an id no
                // other link has: one it shared with Export would leave
                // the keyboard there, and the key still held would export.
                let id = match action {
                    Action::ConfirmResetSettings(true) => ui.scope_id().with("reset"),
                    _ => ui.scope_id().with(("link", count - 1 - index)),
                };
                let link = link(ui, id, pos2(x, middle), width, &text, color, skin);
                // Whatever answered, the keyboard is back on the link that
                // asked: Reset went with the question, and Escape takes
                // the keyboard from wherever it is.
                if answered && matches!(action, Action::ResetSettings) {
                    link.request_focus();
                }
                if pressed(ui, &link) {
                    actions.push(action);
                }
            }
        }
        x += width + FOOT_GAP;
    }

    // "Stored in" whole or left out, then as much of the path as there is
    // room for before the links.
    let stored =
        Text::one(look, role, &skin.say(msgid("Stored in")), palette.secondary).layout(ui.ctx());
    let room = first - FOOT_GAP;
    if left + stored.width() > room {
        return;
    }
    write(ui, left, middle, &stored);
    let at = left + stored.width() + WORD_GAP;
    let path = answers.path.as_str();
    let mono = TextRole::MonoSecondary;
    let fits = |text: &str| at + mono.width(ui.ctx(), look.faces, text) <= room;
    if let Some(cut) = cut_start(path, fits) {
        let width = widgets::paint_text(
            ui,
            at,
            middle,
            Text::one(look, mono, &cut, palette.secondary),
        );
        // A screen reader is told all of it.
        let place = Rect::from_center_size(pos2(at + width / 2.0, middle), vec2(width, LINK));
        widgets::announce(ui, place, path);
    }
}

/// Returns what Settings › Changed's Reset all… asks, the words of its
/// yes, and the sentences that say which of the options it leaves are
/// changed (none where none is). The question and the yes count the rows
/// of `listed` that Reset all resets.
fn changed_question(
    listed: &[(crate::changed::ChangedRow, bool)],
    skin: &Skin,
) -> (String, String, Vec<String>) {
    let now: Vec<crate::changed::ChangedRow> = listed
        .iter()
        .filter(|(_, now)| *now)
        .map(|(row, _)| *row)
        .collect();
    let count = crate::changed::resettable(&now).len();
    let number = crate::i18n::number(skin.locale, count);
    let question = ngettext(
        skin.locale,
        "Reset {count} changed setting to its default?",
        "Reset {count} changed settings to their defaults?",
        count,
    )
    .replace("{count}", &number);
    let held = held_back_words(&crate::changed::held_back(&now))
        .into_iter()
        .map(|left| skin.say(left))
        .collect();
    let yes =
        ngettext(skin.locale, "Reset {count}", "Reset {count}", count).replace("{count}", &number);
    (question, yes, held)
}

/// The name a screen reader is told of Changed with `count` rows changed:
/// the nav's item, and the Keyboard pane's segment.
pub(super) fn changed_count_name(locale: Locale, count: usize) -> String {
    ngettext(locale, "Changed, {n}", "Changed, {n}", count)
        .replace("{n}", &crate::i18n::number(locale, count))
}

/// What Reset all… says it leaves of the `held` options: a whole sentence
/// for each set of the language, the look and the agents' switch, then
/// one of its own for the query history. None where it leaves none.
fn held_back_words(held: &[OptionId]) -> Vec<Msgid> {
    use OptionId::{AgentsOn, HistoryKeep, Language, Look};
    let window: Vec<OptionId> = held
        .iter()
        .copied()
        .filter(|option| *option != HistoryKeep)
        .collect();
    let mut words = Vec::new();
    match window[..] {
        [] => {}
        [Language] => words.push(msgid("Language stays as it is.")),
        [Look] => words.push(msgid("Interface stays as it is.")),
        [AgentsOn] => words.push(msgid("Agents stay as they are.")),
        [Language, Look] => words.push(msgid("Language and Interface stay as they are.")),
        [Language, AgentsOn] => words.push(msgid("Language and Agents stay as they are.")),
        [Look, AgentsOn] => words.push(msgid("Interface and Agents stay as they are.")),
        _ => words.push(msgid("Language, Interface and Agents stay as they are.")),
    }
    if held.contains(&HistoryKeep) {
        words.push(msgid("Query history stays as it is."));
    }
    words
}

/// The Keyboard pane's footer: where the editor's vim keys are set, with a
/// link there, and Export cheat sheet; while Reset all… asks, its question
/// and its answers, which count what `keymap` changed. `(left, right,
/// middle)` is the line it has.
fn keyboard_footer(
    ui: &Ui,
    (left, right, middle): (f32, f32, f32),
    dialog: &SettingsDialog,
    keymap: &Keymap,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let role = TextRole::Secondary;
    let resetting = dialog.keyboard.resetting;
    let changed = super::keyboard::changed_count(keymap, Layout::of(look));
    let parts: Vec<(String, Option<(egui::Color32, Action)>)> = if resetting {
        let asks = ngettext(
            skin.locale,
            "Reset all keyboard shortcuts? Your {n} change will be removed.",
            "Reset all keyboard shortcuts? Your {n} changes will be removed.",
            changed,
        )
        .replace("{n}", &crate::i18n::number(locale, changed));
        vec![
            (asks, None),
            (
                skin.say(msgid("Reset all")),
                Some((palette.danger, Action::ResetAllKeys)),
            ),
            (
                skin.say(msgid("Cancel")),
                Some((palette.accent, Action::AskResetAllKeys(false))),
            ),
        ]
    } else {
        vec![(
            skin.say(msgid("Export cheat sheet")),
            Some((palette.accent, Action::ExportCheatSheet)),
        )]
    };
    let widths: Vec<f32> = parts
        .iter()
        .map(|(text, _)| role.width(ui.ctx(), look.faces, text).ceil())
        .collect();
    let taken = widths.iter().sum::<f32>() + FOOT_GAP * (parts.len() - 1) as f32;
    let first = right - taken;
    let mut x = first;
    for (index, ((text, linked), width)) in parts.into_iter().zip(widths).enumerate() {
        match linked {
            None => {
                widgets::paint_label(ui, x, middle, Text::one(look, role, &text, palette.text));
            }
            Some((color, action)) => {
                let id = ui.scope_id().with(("keyboard-link", index));
                let link = link(ui, id, pos2(x, middle), width, &text, color, skin);
                if resetting && index == 2 && !link.has_focus() {
                    let asked = ui.scope_id().with("keyboard-asked");
                    let once = ui.data(|data| data.get_temp::<bool>(asked)).is_none();
                    if once {
                        ui.data_mut(|data| data.insert_temp(asked, true));
                        link.request_focus();
                    }
                }
                if pressed(ui, &link) {
                    actions.push(action);
                }
            }
        }
        x += width + FOOT_GAP;
    }
    if !resetting {
        ui.data_mut(|data| data.remove_temp::<bool>(ui.scope_id().with("keyboard-asked")));
    }
    if resetting {
        return;
    }
    // Where the editor's vim keys are set, the place named a link there.
    let before = skin.say(msgid("Vim keys for the SQL editor are set in"));
    let place = skin.say(msgid("Editor · Keybindings"));
    let laid = Text::one(look, role, &before, palette.secondary).layout(ui.ctx());
    if left + laid.width() > first - FOOT_GAP {
        return;
    }
    write(ui, left, middle, &laid);
    let at = left + laid.width() + WORD_GAP;
    let width = role.width(ui.ctx(), look.faces, &place).ceil();
    if at + width > first - FOOT_GAP {
        return;
    }
    let id = ui.scope_id().with("keyboard-editor-keys");
    let to_editor = link(
        ui,
        id,
        pos2(at, middle),
        width,
        &place,
        palette.accent,
        skin,
    );
    if pressed(ui, &to_editor) {
        actions.push(Action::ShowSetting(OptionId::EditorKeys));
    }
    widgets::paint_text(
        ui,
        at + width,
        middle,
        Text::one(look, role, ".", palette.secondary),
    );
}

/// A link of the footer: `text`, `width` wide from `at` on its middle, in
/// `color`. Tab reaches it, and Space and Enter press it: [`pressed`] says
/// when.
pub(super) fn link(
    ui: &Ui,
    id: egui::Id,
    at: egui::Pos2,
    width: f32,
    text: &str,
    color: egui::Color32,
    skin: &Skin,
) -> egui::Response {
    let Skin { look, palette, .. } = *skin;
    let rect = Rect::from_min_size(pos2(at.x, at.y - LINK / 2.0), vec2(width, LINK));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
    // The accent has a colour of its own under the pointer. The danger
    // colour has none.
    let color = if response.hovered() && color == palette.accent {
        palette.accent_hover
    } else {
        color
    };
    let role = TextRole::Secondary;
    widgets::paint_text(ui, at.x, at.y, Text::one(look, role, text, color));
    focus::hint(ui, &response, rect, Ring::Outer { radius: 3 });
    response
}

/// Whether `link` was pressed in this frame: by the pointer, by a screen
/// reader, or by a key that was not down before. egui counts every repeat
/// of a held Space or Enter as a press, and each would start another file
/// manager or open another dialog to save in.
pub(super) fn pressed(ui: &Ui, link: &egui::Response) -> bool {
    if !link.clicked() {
        return false;
    }
    if link.clicked_by(egui::PointerButton::Primary) {
        return true;
    }
    let (mut fresh, mut repeated) = (false, false);
    ui.input(|input| {
        for event in &input.events {
            if let egui::Event::Key {
                key: egui::Key::Space | egui::Key::Enter,
                pressed: true,
                repeat,
                ..
            } = event
            {
                if *repeat {
                    repeated = true;
                } else {
                    fresh = true;
                }
            }
        }
    });
    // A screen reader's press comes with no key at all.
    fresh || !repeated
}

/// `text` if it `fits`, or the most of its end that does after `…`: a
/// path keeps the file's name. None when no character of it fits.
fn cut_start(text: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    if fits(text) {
        return Some(text.to_owned());
    }
    text.char_indices()
        .skip(1)
        .map(|(at, _)| format!("…{}", &text[at..]))
        .find(|cut| fits(cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_all_says_which_held_back_options_it_leaves() {
        use crate::changed::{ChangedRow, held_back};
        use OptionId::{AgentsOn, HistoryKeep, Language, Look, PageSize};
        let said = |options: &[OptionId]| {
            let mut rows: Vec<ChangedRow> =
                options.iter().copied().map(ChangedRow::Option).collect();
            // A row Reset all resets is no part of it.
            rows.push(ChangedRow::Option(PageSize));
            held_back_words(&held_back(&rows))
        };
        assert_eq!(said(&[]), Vec::<Msgid>::new());
        // The query history has a sentence of its own, after the others'.
        assert_eq!(
            said(&[HistoryKeep]),
            vec![msgid("Query history stays as it is.")]
        );
        assert_eq!(
            said(&[HistoryKeep, Language]),
            vec![
                msgid("Language stays as it is."),
                msgid("Query history stays as it is.")
            ]
        );
        for (options, words) in [
            (&[Language][..], "Language stays as it is."),
            (&[Look], "Interface stays as it is."),
            (&[AgentsOn], "Agents stay as they are."),
            (
                &[Language, Look],
                "Language and Interface stay as they are.",
            ),
            (
                &[Language, AgentsOn],
                "Language and Agents stay as they are.",
            ),
            (&[Look, AgentsOn], "Interface and Agents stay as they are."),
            // In the order the pane lists them, whatever the rows'.
            (&[AgentsOn, Look], "Interface and Agents stay as they are."),
            (
                &[Language, Look, AgentsOn],
                "Language, Interface and Agents stay as they are.",
            ),
        ] {
            assert_eq!(said(options), vec![msgid(words)], "{options:?}");
        }
    }

    #[test]
    fn the_counts_of_changed_take_each_language_s_plural_forms() {
        let reset = |locale, count: usize| {
            ngettext(locale, "Reset {count}", "Reset {count}", count)
                .replace("{count}", &count.to_string())
        };
        // Russian has three forms, Brazilian Portuguese two.
        for count in [1, 3, 5] {
            assert_eq!(
                changed_count_name(Locale::Russian, count),
                format!("Изменённые, {count}")
            );
            assert_eq!(reset(Locale::Russian, count), format!("Сбросить {count}"));
        }
        for count in [1, 2] {
            assert_eq!(
                changed_count_name(Locale::BrazilianPortuguese, count),
                format!("Alterados, {count}")
            );
            assert_eq!(
                reset(Locale::BrazilianPortuguese, count),
                format!("Redefinir {count}")
            );
        }
        assert_eq!(changed_count_name(Locale::English, 1), "Changed, 1");
    }

    #[test]
    fn a_path_too_long_for_its_room_is_cut_at_its_start() {
        let path = "~/.config/tabletist/settings.toml";
        let within = |room: usize| cut_start(path, |text| text.chars().count() <= room);
        assert_eq!(within(40).as_deref(), Some(path));
        assert_eq!(within(33).as_deref(), Some(path));
        assert_eq!(within(24).as_deref(), Some("…tabletist/settings.toml"));
        assert_eq!(within(2).as_deref(), Some("…l"));
        assert_eq!(within(1), None);
        // Cut between characters, never inside one.
        let cut = cut_start("~/Büro/settings.toml", |text| text.chars().count() <= 18);
        assert_eq!(cut.as_deref(), Some("…üro/settings.toml"));
    }

    #[test]
    fn a_size_that_is_not_in_the_list_takes_its_place_among_the_others() {
        assert_eq!(log_days(30), Settings::LOG_DAYS);
        assert_eq!(log_days(14), [7, 14, 30, 90, 365]);
        assert_eq!(page_sizes(1_000), Settings::PAGE_SIZES);
        assert_eq!(page_sizes(300), [100, 300, 500, 1_000, 5_000, 10_000]);
        assert_eq!(page_sizes(20), [20, 100, 500, 1_000, 5_000, 10_000]);
    }

    #[test]
    fn every_option_s_segment_tables_agree() {
        let settings = Settings::default();
        for option in OptionId::ALL {
            let words = segment_words(option);
            // An option has words exactly where it has a segment picked.
            assert_eq!(
                words.is_empty(),
                segment_index(option, &settings, false).is_none(),
                "{option:?}"
            );
            assert_eq!(
                words.is_empty(),
                segment_index(option, &settings, true).is_none(),
                "{option:?}"
            );
            if let Some(index) = segment_index(option, &settings, false) {
                assert!(index < words.len(), "{option:?}");
            }
            // Every segment it draws sets a value of its own.
            let values: Vec<OptionValue> = (0..words.len())
                .map(|index| segment_value(option, index))
                .collect();
            for (index, value) in values.iter().enumerate() {
                assert!(!values[..index].contains(value), "{option:?} {value:?}");
            }
        }
    }
}
