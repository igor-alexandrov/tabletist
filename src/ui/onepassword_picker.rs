//! The picker of a password's place in 1Password, over the connection
//! dialog: a list of accounts, then of vaults, items and an item's hidden
//! fields, one at a time, with a search over what is listed. The search
//! keeps the keyboard; the arrows move the highlight and Enter chooses. A
//! click opens an account, a vault or an item, and only highlights a field,
//! which the button then puts in the form. A new connection's draft is
//! taken the same way, from the item's password.

use egui::accesskit::Role;
use egui::{CornerRadius, Id, Margin, Rect, Sense, Ui, UiBuilder, WidgetInfo, vec2};

use crate::i18n::{Msgid, msgid};
use crate::keymap::{Command, Scope};
use crate::model::Action;
use crate::onepassword_picker::{Browse, Found, Picker, Purpose, Row, State, Step};
use crate::typography::{Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec, FieldStyle};
use crate::ui::{Paint, terminal_dialog};

/// The rows that show before the list scrolls.
const ROWS_SHOWN: f32 = 9.0;

fn picker_id() -> Id {
    Id::unique("onepassword-picker")
}

fn title(step: Step, purpose: Purpose) -> Msgid {
    match step {
        Step::Account => msgid("Choose a 1Password account"),
        Step::Vault => msgid("Choose a vault"),
        Step::Item => match purpose {
            Purpose::Password => msgid("Choose an item"),
            Purpose::Draft => msgid("Choose a Database item"),
        },
        Step::Field => match purpose {
            Purpose::Password => msgid("Choose the password's field"),
            Purpose::Draft => msgid("Start a connection from this item"),
        },
    }
}

fn find(step: Step) -> Msgid {
    match step {
        Step::Account => msgid("Find an account"),
        Step::Vault => msgid("Find a vault"),
        Step::Item => msgid("Find an item"),
        Step::Field => msgid("Find a field"),
    }
}

/// What a list with no rows at all says.
fn none_listed(step: Step, purpose: Purpose) -> Msgid {
    match step {
        Step::Account => msgid(
            "No accounts. Sign in to the 1Password app, and turn on the integration with \
             1Password CLI in its Developer settings.",
        ),
        Step::Vault => msgid("This account has no vaults."),
        Step::Item => match purpose {
            Purpose::Password => msgid("This vault has no items."),
            Purpose::Draft => msgid("This vault has no Database items."),
        },
        Step::Field => match purpose {
            Purpose::Password => msgid("This item has no hidden field, such as a password."),
            Purpose::Draft => {
                msgid("This item has no password. The connection starts without one.")
            }
        },
    }
}

/// What the view asks this frame, before it is an [`Action`].
struct Asks {
    purpose: Purpose,
    /// The list drawn: what is asked of a row is of it.
    step: Step,
    asked: Vec<Browse>,
}

impl Asks {
    fn light(&mut self, index: usize) {
        let step = self.step;
        self.asked.push(Browse::Light { step, index });
    }

    fn choose(&mut self, index: usize) {
        let step = self.step;
        self.asked.push(Browse::Choose { step, index });
    }
}

/// The frame's presses of the picker's own keys.
#[derive(Default)]
struct Keys {
    moved: isize,
    choose: bool,
}

/// Draws the picker over the window, and returns what it asks for.
pub fn show(ctx: &egui::Context, paint: Paint, picker: &mut Picker) -> Vec<Action> {
    let Paint { palette, look, .. } = paint;
    let mut asks = Asks {
        purpose: picker.purpose(),
        step: picker.step(),
        asked: Vec::new(),
    };
    let frame = widgets::modal_frame(&look, &palette);
    let radius = look.dialog_radius.saturating_sub(frame.stroke.width as u8);
    let frame = if look.terminal {
        frame.inner_margin(Margin::ZERO)
    } else {
        frame
    };
    widgets::modal(picker_id(), &look, &palette)
        .frame(frame)
        .show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 80.0).clamp(280.0, 520.0);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            head(ui, paint, picker, radius);
            // The keys come before the search, which would take Enter as
            // the end of its edit; but not from a button that has the
            // keyboard, whose own Enter is.
            let keys = keys(ui, paint, &mut asks);
            if look.terminal {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(18, 12))
                    .show(ui, |ui| lists(ui, paint, picker, &keys, &mut asks));
            } else {
                ui.add_space(12.0);
                lists(ui, paint, picker, &keys, &mut asks);
                ui.add_space(16.0);
            }
            foot(ui, paint, picker, radius, &mut asks);
        });
    asks.asked
        .into_iter()
        .map(Action::BrowseOnePassword)
        .collect()
}

/// The keys of the frame. The move and the choice are the list's to make,
/// once the search has taken what was typed.
fn keys(ui: &Ui, paint: Paint, asks: &mut Asks) -> Keys {
    let ctx = ui.ctx();
    let (keymap, layout) = (crate::ui::keys::published(ctx), paint.layout());
    let on_button = ctx
        .memory(|memory| memory.focused())
        .is_some_and(|id| id != picker_id() && Some(id) != field_id(ctx));
    ctx.input_mut(|input| {
        let mut asked =
            |command| crate::ui::keys::asked(input, &keymap, layout, command, Scope::Prompt, true);
        if asked(Command::CloseBrowse).count > 0 {
            asks.asked.push(Browse::Close);
        }
        // A press of its own each: held, one would leave list after list.
        if asked(Command::BrowseBack).fresh {
            asks.asked.push(Browse::Back);
        }
        if on_button {
            return Keys::default();
        }
        let next = asked(Command::BrowseNext).count as isize;
        let previous = asked(Command::BrowsePrevious).count as isize;
        Keys {
            moved: next - previous,
            choose: asked(Command::BrowseChoose).fresh,
        }
    })
}

/// The search field as it was drawn last: `filter_field` names its own.
fn field_id(ctx: &egui::Context) -> Option<Id> {
    ctx.data(|data| data.get_temp(picker_id().with("field")))
}

/// Whether a key held down is what this frame's presses are: a button that
/// became another must not be pressed by the same key again.
fn held(ui: &Ui) -> bool {
    ui.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Key { repeat: true, .. }))
    })
}

/// The title, and what was chosen on the way to this list.
fn head(ui: &mut Ui, paint: Paint, picker: &Picker, radius: u8) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let title = look.label(&title(picker.step(), picker.purpose()).say(locale));
    let path = picker.path().collect::<Vec<_>>().join(" › ");
    if look.terminal {
        let head = terminal_dialog::head(ui, radius, palette.panel, &palette);
        let (left, y) = (head.left() + 18.0, terminal_dialog::head_line(head));
        let text = Text::one(&look, TextRole::OGroup, &title, palette.text);
        let width = widgets::paint_text(ui, left, y, text);
        widgets::announce(ui, head, &title);
        let left = left + width + 10.0;
        let place = Rect::from_min_max(egui::pos2(left, head.top()), head.right_bottom());
        line(ui, paint, place, 0.0, 18.0, &path, palette.dim);
        if !path.is_empty() {
            widgets::announce(ui, place, &path);
        }
        return;
    }
    widgets::label(
        ui,
        widgets::dialog_title(&look),
        &title,
        palette.text,
        &look,
    );
    // Kept while it is empty, so that the lists stay where they are.
    ui.add_space(4.0);
    let height = widgets::secondary(&look).row_height(ui.ctx(), look.faces);
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    line(ui, paint, place, 0.0, 0.0, &path, palette.dim);
    if !path.is_empty() {
        widgets::announce(ui, place, &path);
    }
}

/// `text` on one line in `place`, `left` and `right` in from its edges, cut
/// with "…" where it is longer.
fn line(
    ui: &Ui,
    paint: Paint,
    place: Rect,
    left: f32,
    right: f32,
    text: &str,
    color: egui::Color32,
) -> f32 {
    let look = paint.look;
    let role = TextRole::pick(&look, widgets::secondary(&look), TextRole::OBody);
    let mut text = Text::one(&look, role, text, color);
    let room = (place.width() - left - right).max(0.0);
    text.job_mut().wrap = egui::text::TextWrapping::truncate_at_width(room);
    widgets::paint_text(ui, place.left() + left, place.center().y, text)
}

/// The search, and under it the list or what stands in its place.
fn lists(ui: &mut Ui, paint: Paint, picker: &mut Picker, keys: &Keys, asks: &mut Asks) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let step = picker.step();
    let hint = say(find(step));
    let size = vec2(ui.available_width(), look.control_height + 2.0);
    let style = FieldStyle {
        fill: Some(palette.window),
        boxed: true,
        role: TextRole::pick(&look, TextRole::UiBody, TextRole::OField),
    };
    let field = widgets::filter_field(ui, picker.search_mut(), &hint, size, style, &look, &palette);
    ui.ctx()
        .data_mut(|data| data.insert_temp(picker_id().with("field"), field.id));
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label(&*hint));
    // A press anywhere else takes the keyboard from it, and a row, the
    // title or a list's empty part takes none: it has it back once the
    // press ends. A button the Tab key reached keeps it.
    let let_go = ui.input(|input| input.pointer.any_released());
    if let_go && ui.memory(|memory| memory.focused().is_none()) {
        picker.focus_search = true;
    }
    // Asked until it has it: on its first frame the picker is not yet the
    // window's top layer.
    if picker.focus_search {
        if field.has_focus() {
            picker.focus_search = false;
        } else {
            field.request_focus();
        }
    }
    ui.add_space(8.0);
    let row_height = look.control_height.max(26.0);
    let room = (ui.ctx().content_rect().height() - 300.0).max(row_height * 3.0);
    let height = (row_height * ROWS_SHOWN).min(room);
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(place).id_salt("list"));
    let rows = picker.rows();
    match picker.state() {
        State::Loading(_) => loading(&mut inner, paint),
        State::Failed(failure) => {
            let why = crate::format::browse_failure(locale, failure);
            said(&mut inner, paint, &why, palette.danger);
            inner.add_space(10.0);
            let again = say(msgid("Try again"));
            let pressed = ButtonSpec::new(&again)
                .show(&mut inner, look.control_height, &look, &palette)
                .clicked();
            if pressed && !held(&inner) {
                asks.asked.push(Browse::Retry);
            }
        }
        State::Found(Found::Refused(refusal)) => {
            said(&mut inner, paint, &say(refusal.words()), palette.danger);
        }
        State::Found(_) if rows.is_empty() => {
            if keys.choose
                && let Some(index) = taken(picker)
            {
                asks.choose(index);
            }
            let nothing = if picker.is_empty() {
                none_listed(step, picker.purpose())
            } else {
                msgid("Nothing found")
            };
            said(&mut inner, paint, &say(nothing), palette.dim);
        }
        State::Found(_) => {
            let before = picker.lit_in(&rows);
            let lit = before.saturating_add_signed(keys.moved).min(rows.len() - 1);
            if lit != before {
                asks.light(rows[lit].index);
            }
            if keys.choose {
                asks.choose(rows[lit].index);
            }
            list(&mut inner, paint, &rows, (lit, row_height), field.id, asks);
        }
    }
    // Where a draft leads, before it is one.
    if let State::Found(Found::Draft { draft, .. }) = picker.state() {
        ui.add_space(8.0);
        let address = draft.address();
        let engine = draft.driver.label();
        let text = match address.is_empty() {
            true => engine.to_owned(),
            false => format!("{engine}: {address}"),
        };
        said(ui, paint, &text, palette.text);
        if draft.is_partial() {
            ui.add_space(4.0);
            let words = msgid("The item has no server or no username. Fill it in on the form.");
            said(ui, paint, &say(words), palette.warning);
        }
    }
    if let Some(words) = under(picker, &rows) {
        ui.add_space(8.0);
        let color = match words.1 {
            true => palette.warning,
            false => palette.dim,
        };
        let text = say(words.0);
        said(ui, paint, &text, color);
    }
}

/// The row of the last list that its button takes: the highlighted one, or
/// the item itself where it has no password to highlight.
fn taken(picker: &Picker) -> Option<usize> {
    if picker.step() != Step::Field {
        return None;
    }
    let rows = picker.rows();
    match picker.state() {
        State::Found(Found::Draft { .. }) if picker.is_empty() => Some(0),
        _ => rows.get(picker.lit_in(&rows)).map(|row| row.index),
    }
}

/// What stands under the list, and whether it is a warning.
fn under(picker: &Picker, rows: &[Row<'_>]) -> Option<(Msgid, bool)> {
    let State::Found(found) = picker.state() else {
        return None;
    };
    match found {
        Found::Accounts(_) if rows.iter().any(|row| row.shared) => Some((
            msgid(
                "Several people are signed in to one account. A connection keeps only the \
                 account, so 1Password could answer as any of them. Keep one signed in to use it.",
            ),
            true,
        )),
        Found::Fields { left_out: true, .. } => Some((
            msgid(
                "A hidden field is not listed, as its ID does not name it alone. Only the \
                 field's place goes into the connection.",
            ),
            true,
        )),
        Found::Fields { .. } => Some((
            msgid("Only the field's place goes into the connection. Its value is never shown."),
            false,
        )),
        Found::Draft { .. } => Some((
            msgid("Nothing is saved or connected until you choose to."),
            false,
        )),
        Found::Accounts(_) | Found::Vaults(_) | Found::Items(_) | Found::Refused(_) => None,
    }
}

/// Words across `ui`, read out as they appear.
fn said(ui: &mut Ui, paint: Paint, text: &str, color: egui::Color32) {
    let look = paint.look;
    let laid = Text::one(&look, widgets::secondary(&look), text, color)
        .wrap(ui.available_width())
        .layout(ui.ctx());
    let (place, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), place.min);
    widgets::announce_polite(ui, place, text);
}

/// 1Password is asked, and may be asking the person.
fn loading(ui: &mut Ui, paint: Paint) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mark = if look.terminal { 10.0 } else { 12.0 };
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(mark).color(palette.dim));
        ui.add_space(6.0);
        let words = msgid("Asking 1Password. It may ask you to allow it.");
        said(ui, paint, &look.label(&words.say(locale)), palette.dim);
    });
}

/// The rows, the one at `lit` highlighted and brought into sight when it
/// moves. None takes the keyboard: the search, `field`, names the lit one.
fn list(
    ui: &mut Ui,
    paint: Paint,
    rows: &[Row<'_>],
    (lit, row_height): (usize, f32),
    field: Id,
    asks: &mut Asks,
) {
    let width = ui.available_width();
    let seen_id = picker_id().with("lit");
    // The list and its row: another list starts at its own.
    let now = (asks.step as usize, rows[lit].index, rows.len());
    let reveal = ui.data_mut(|data| {
        let before = data.get_temp::<(usize, usize, usize)>(seen_id);
        data.insert_temp(seen_id, now);
        before != Some(now)
    });
    let list_id = picker_id().with("rows");
    let name = paint
        .look
        .label(&title(asks.step, asks.purpose).say(paint.locale));
    egui::ScrollArea::vertical()
        .id_salt(asks.step as usize)
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let total = row_height * rows.len() as f32;
            ui.set_height(total);
            ui.set_width(width);
            let origin = ui.max_rect().min;
            let whole = Rect::from_min_size(origin, vec2(width, total));
            ui.interact(whole, list_id, Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Unknown, true, &name));
            ui.ctx().accesskit_node_builder(list_id, |node| {
                node.set_role(Role::ListBox);
                node.set_size_of_set(rows.len());
            });
            let mut inner = ui.new_child(
                UiBuilder::new()
                    .max_rect(ui.max_rect())
                    .accessibility_parent(list_id),
            );
            for (at, row) in rows.iter().enumerate() {
                let top = row_height * at as f32;
                let place = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, row_height));
                if at == lit && reveal {
                    inner.scroll_to_rect(place, None);
                }
                let seen = top + row_height >= viewport.min.y && top <= viewport.max.y;
                if !seen && at != lit {
                    continue;
                }
                let response = one(&mut inner, paint, row, place, at == lit);
                inner.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_position_in_set(at + 1);
                    node.set_size_of_set(rows.len());
                });
                if at == lit {
                    let option = response.id.accesskit_id();
                    inner
                        .ctx()
                        .accesskit_node_builder(field, |node| node.set_active_descendant(option));
                }
                if response.clicked() {
                    match asks.step {
                        Step::Account | Step::Vault | Step::Item => asks.choose(row.index),
                        Step::Field => asks.light(row.index),
                    }
                }
            }
        });
}

/// One row: its name, and what tells it from one of the same name at the
/// right. A click chooses it and leaves the keyboard in the search.
fn one(ui: &mut Ui, paint: Paint, row: &Row<'_>, place: Rect, lit: bool) -> egui::Response {
    let Paint { palette, look, .. } = paint;
    let id = picker_id().with(("row", row.index));
    let sense = if row.shared {
        Sense::hover()
    } else {
        Sense::CLICK
    };
    let response = ui.interact(place, id, sense);
    let name = if row.detail.is_empty() {
        row.name.to_owned()
    } else {
        format!("{}, {}", row.name, row.detail)
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Unknown, !row.shared, &name));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::ListBoxOption);
        node.set_selected(lit);
        if row.shared {
            node.set_disabled();
        }
    });
    let corner = if look.terminal {
        CornerRadius::ZERO
    } else {
        CornerRadius::same(6)
    };
    if lit {
        ui.painter().rect_filled(place, corner, palette.selection);
        if look.terminal {
            let bar = Rect::from_min_size(place.min, vec2(3.0, place.height()));
            ui.painter().rect_filled(bar, corner, palette.accent);
        }
    } else if response.hovered() && !row.shared {
        ui.painter()
            .rect_filled(place, corner, palette.text.gamma_multiply(0.08));
    }
    // The detail takes up to half the row, the name what is left.
    let role = widgets::body(&look);
    let cut = |text: &str, color, room: f32| {
        let mut text = Text::one(&look, role, text, color);
        text.job_mut().wrap = egui::text::TextWrapping::truncate_at_width(room);
        text
    };
    let room = place.width() - 20.0;
    let y = place.center().y;
    let mut left_over = room;
    if !row.detail.is_empty() {
        let detail = cut(row.detail, palette.dim, room / 2.0);
        left_over -= widgets::paint_text_right(ui, place.right() - 10.0, y, detail) + 12.0;
    }
    let ink = if row.shared {
        palette.dim
    } else {
        palette.text
    };
    widgets::paint_text(ui, place.left() + 10.0, y, cut(row.name, ink, left_over));
    response
}

/// Back, Cancel, and on the last list the button that takes the field.
fn foot(ui: &mut Ui, paint: Paint, picker: &Picker, radius: u8, asks: &mut Asks) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let rows = picker.rows();
    let lit = rows.get(picker.lit_in(&rows)).map(|row| row.index);
    let taken = taken(picker);
    let (take, take_key) = match picker.purpose() {
        Purpose::Password => (msgid("Use this field"), msgid("use this field")),
        Purpose::Draft => (msgid("Fill in the form"), msgid("fill in the form")),
    };
    let held = held(ui);
    if look.terminal {
        let foot = terminal_dialog::foot(ui, radius, &palette);
        let ctx = ui.ctx().clone();
        let written = |command| crate::ui::keys::written(&ctx, &look, command);
        let moves = crate::ui::keys::written_together(
            &ctx,
            &look,
            &[Command::BrowseNext, Command::BrowsePrevious],
        );
        let (enter, back, esc) = (
            written(Command::BrowseChoose),
            written(Command::BrowseBack),
            written(Command::CloseBrowse),
        );
        let words = [
            msgid("move"),
            msgid("choose"),
            take_key,
            msgid("back"),
            msgid("cancel"),
        ]
        .map(say);
        let names = [take, msgid("Back"), msgid("Cancel")].map(|name| name.say(locale));
        let key = |key, label, button, lead| terminal_dialog::Key {
            key,
            label,
            button,
            lead,
            disabled: None,
        };
        // Each hint, and what a press on it asks for.
        let mut keys = Vec::new();
        if !rows.is_empty() {
            keys.push((key(&moves, &words[0], None, false), None));
        }
        match taken {
            Some(index) => keys.push((
                key(&enter, &words[2], Some(&names[0]), true),
                Some(Browse::Choose {
                    step: Step::Field,
                    index,
                }),
            )),
            None if lit.is_some() => {
                keys.push((key(&enter, &words[1], None, true), None));
            }
            None => {}
        }
        if picker.can_go_back() {
            keys.push((
                key(&back, &words[3], Some(&names[1]), false),
                Some(Browse::Back),
            ));
        }
        keys.push((
            key(&esc, &words[4], Some(&names[2]), false),
            Some(Browse::Close),
        ));
        let (hints, asked): (Vec<_>, Vec<_>) = keys.into_iter().unzip();
        let pressed = terminal_dialog::keys(ui, foot, 0.0, &hints, &look, &palette);
        if let Some(browse) = pressed.and_then(|at| asked[at])
            && !held
        {
            asks.asked.push(browse);
        }
        return;
    }
    let height = look.control_height;
    ui.horizontal(|ui| {
        if picker.can_go_back() {
            let back = say(msgid("Back"));
            let back = ButtonSpec::new(&back).show(ui, height, &look, &palette);
            if back.clicked() && !held {
                asks.asked.push(Browse::Back);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(index) = taken {
                let take = say(take);
                let take = ButtonSpec::new(&take)
                    .primary()
                    .show(ui, height, &look, &palette);
                if take.clicked() && !held {
                    asks.choose(index);
                }
            }
            let cancel = say(msgid("Cancel"));
            let cancel = ButtonSpec::new(&cancel).show(ui, height, &look, &palette);
            if cancel.clicked() {
                asks.asked.push(Browse::Close);
            }
        });
    });
}
