//! Settings › Changed on the sheet (macOS, Windows): each listed row with
//! its control, its default and its reset, under its pane's name.

use crate::i18n::msgid;
use crate::keymap::Command;
use crate::settings::{
    Autocomplete, Commas, EditorKeys, EnvBar, Indent, KeywordCase, Mode, NewTab, OptionId,
    OptionValue, RowHeight, RunScope, Settings, Timestamps,
};
use crate::theme::{DataFace, Look};

use super::sheet::Skin;

/// The defaults as `look` shows them, by `settings::shown`'s rules: a
/// value that follows the look is the look's.
pub(super) fn defaults_shown(look: &Look) -> Settings {
    super::shown_in(&Settings::default(), look)
}

/// `option`'s value in `settings`, in the words its control says it in:
/// a segment's word, a menu's choice, or On and Off for a switch. Row
/// density is said without its rows' height.
pub(super) fn words(
    ctx: &egui::Context,
    option: OptionId,
    settings: &Settings,
    skin: &Skin,
) -> String {
    let Skin { look, locale, .. } = *skin;
    let say = |text| skin.say(text);
    match settings.value(option) {
        OptionValue::Language(language) => super::language_text(locale, language, skin.language),
        OptionValue::OnLaunch(launch) => super::launch_text(locale, &launch, skin.connections),
        OptionValue::PageSize(size) => crate::i18n::number(locale, size),
        OptionValue::Timestamps(Timestamps::Second) => say(msgid("To the second")),
        OptionValue::Timestamps(Timestamps::Full) => say(msgid("Full precision")),
        OptionValue::Tz(zone) => super::zone_text(locale, &zone, skin.system),
        OptionValue::GroupDigits(grouped) => {
            if grouped.unwrap_or_default() {
                crate::i18n::numbers::group_number(locale, "1240.50").into_owned()
            } else {
                "1240.50".to_owned()
            }
        }
        OptionValue::IdleDisconnect(idle) => super::idle_text(locale, idle),
        OptionValue::LogDays(days) => super::days(locale, days),
        OptionValue::Look(choice) => {
            if choice.is_some_and(crate::settings::LookChoice::terminal) {
                say(msgid("Omarchy"))
            } else {
                say(msgid("Classic"))
            }
        }
        OptionValue::Theme(_) => match settings.theme.mode() {
            Mode::System => say(msgid("System")),
            Mode::Light => say(msgid("Light")),
            Mode::Dark => say(msgid("Dark")),
        },
        OptionValue::InterfaceScale(scale) => super::sheet::scale_words(scale, skin),
        OptionValue::Font(font) => match DataFace::of(font.as_deref()) {
            Ok(face) => face.name().unwrap_or_default().to_owned(),
            Err(installed) => installed.to_owned(),
        },
        OptionValue::FontSize(_) => super::sheet::size_words(settings.font_size_in(look.terminal)),
        OptionValue::RowHeight(height) => match height {
            RowHeight::Compact => say(msgid("Compact")),
            RowHeight::Regular => say(msgid("Regular")),
            RowHeight::Roomy => say(msgid("Roomy")),
        },
        OptionValue::TableList(list) => {
            if list.flat() {
                say(msgid("Flat"))
            } else {
                say(msgid("Grouped by prefix"))
            }
        }
        OptionValue::EnvBar(EnvBar::Label) => say(msgid("Stripe only")),
        OptionValue::EnvBar(EnvBar::Tint) => say(msgid("Tint + stripe")),
        OptionValue::NewTab(NewTab::Connection) => say(msgid("Follow connection")),
        OptionValue::NewTab(NewTab::ReadOnly) => say(msgid("Read-only transaction")),
        OptionValue::RowLimit(limit) => crate::ui::sql_editor::limit_words(limit, look, locale),
        OptionValue::Timeout(secs) => super::sheet::timeout_words(secs, skin),
        OptionValue::RunScope(RunScope::All) => say(msgid("Whole tab")),
        OptionValue::RunScope(RunScope::Statement) => say(msgid("Statement at cursor")),
        OptionValue::EditorKeys(_) => match settings.editor_keys_in(look.terminal) {
            EditorKeys::Vim => say(msgid("Vim")),
            EditorKeys::Standard => say(msgid("Standard")),
        },
        OptionValue::Indent(indent) => match indent {
            Indent::Two => say(msgid("2 spaces")),
            Indent::Four => say(msgid("4 spaces")),
            Indent::Tab => say(msgid("Tab")),
        },
        OptionValue::Autocomplete(choice) => match choice {
            Autocomplete::Typing => say(msgid("As you type")),
            // The key that asks for a list, as the keymap writes it.
            Autocomplete::Manual => say(msgid("On {key}")).replace(
                "{key}",
                crate::ui::keys::written(ctx, look, Command::Complete).as_str(),
            ),
            Autocomplete::Off => say(msgid("Off")),
        },
        OptionValue::Keywords(_) => match settings.keywords_in(look.terminal) {
            KeywordCase::Upper => say(msgid("UPPERCASE")),
            KeywordCase::Lower => say(msgid("lowercase")),
            KeywordCase::Keep => say(msgid("Keep")),
        },
        OptionValue::Commas(Commas::Leading) => say(msgid("Leading")),
        OptionValue::Commas(Commas::Trailing) => say(msgid("Trailing")),
        OptionValue::HistoryKeep(keep) => super::sheet::history_words(keep, skin),
        OptionValue::UpdatesCheck(check) => super::check_text(locale, check),
        // Every switch: On or Off.
        value => {
            if super::is_on(&value) {
                say(msgid("On"))
            } else {
                say(msgid("Off"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme::Palette;

    #[test]
    fn defaults_are_said_in_the_words_their_controls_use() {
        let look = Look::macos();
        let palette = Palette::light();
        let skin = Skin {
            look: &look,
            palette: &palette,
            locale: Locale::English,
            system: None,
            language: None,
            zones: &[],
            connections: &[],
            fonts: super::super::sheet::DataFonts {
                installed: &[],
                missing: None,
            },
            asked: None,
        };
        let ctx = egui::Context::default();
        let defaults = defaults_shown(&look);
        let say = |option| words(&ctx, option, &defaults, &skin);
        assert_eq!(say(OptionId::Timestamps), "To the second");
        assert_eq!(say(OptionId::Indent), "2 spaces");
        assert_eq!(say(OptionId::Theme), "System");
        assert_eq!(say(OptionId::RowHeight), "Regular");
        assert_eq!(say(OptionId::PageSize), "1,000");
        assert_eq!(say(OptionId::Keywords), "UPPERCASE");
        assert_eq!(say(OptionId::IdleDisconnect), "After 30 min");
        assert_eq!(say(OptionId::Look), "Classic");
    }
}
