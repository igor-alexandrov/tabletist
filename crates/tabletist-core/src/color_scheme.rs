//! The desktop's light or dark on Linux, which the window does not say
//! there (winit has no system theme on Linux): the XDG desktop portal's
//! `color-scheme` in `org.freedesktop.appearance`. GNOME's and KDE's
//! portals serve it, and the GTK one Omarchy and other Hyprland desktops
//! run, which reads GNOME's `color-scheme` setting; a Flatpak reaches it
//! too. It is read once before the first frame, and followed through the
//! portal's `SettingChanged` after. On macOS and Windows the window says,
//! and nothing here is read.
//!
//! The desktop names neither where it has no portal, its portal does not
//! serve the key, or it says "no preference": then the theme is dark
//! ([`crate::theme::resolve`]).
//!
//! `fastframe_desktop::setting` reads a portal setting too, but only one
//! that is a string, and `color-scheme` is a number.

/// The portal's namespace and key for the light or dark the desktop
/// prefers.
pub const NAMESPACE: &str = "org.freedesktop.appearance";
pub const KEY: &str = "color-scheme";

/// The light or dark a `color-scheme` value names: 1 prefers dark, 2
/// prefers light. 0 is "no preference", and the portal may add values:
/// neither names one.
pub fn of_portal(value: u32) -> Option<egui::Theme> {
    match value {
        1 => Some(egui::Theme::Dark),
        2 => Some(egui::Theme::Light),
        _ => None,
    }
}

/// The light or dark the desktop prefers, read once. `None` off Linux,
/// without a session bus or a portal, or where the portal does not say.
/// The caller bounds how long it waits.
pub async fn read() -> Option<egui::Theme> {
    #[cfg(target_os = "linux")]
    {
        let connection = zbus::Connection::session().await.ok()?;
        portal::read(&connection).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Says the light or dark the desktop prefers through `told`, now and on
/// each change, for as long as the session bus is there. Nothing off
/// Linux or without a session bus.
pub async fn follow(told: impl Fn(Option<egui::Theme>)) {
    #[cfg(target_os = "linux")]
    if let Err(error) = portal::follow(&told).await {
        log::info!("the desktop's light or dark is not followed: {error}");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = told;
}

#[cfg(target_os = "linux")]
mod portal {
    use std::pin::Pin;

    use zbus::export::futures_core::Stream;
    use zbus::zvariant::{OwnedValue, Value};

    use super::{KEY, NAMESPACE, of_portal};

    const INTERFACE: &str = "org.freedesktop.portal.Settings";
    const PATH: &str = "/org/freedesktop/portal/desktop";

    pub(super) async fn read(connection: &zbus::Connection) -> Option<egui::Theme> {
        let proxy = zbus::Proxy::new(
            connection,
            "org.freedesktop.portal.Desktop",
            PATH,
            INTERFACE,
        )
        .await
        .ok()?;
        // `ReadOne` (the portal's version 2), or the older `Read`, which
        // wraps the value in a second variant.
        let value: OwnedValue = match proxy.call("ReadOne", &(NAMESPACE, KEY)).await {
            Ok(value) => value,
            Err(_) => proxy.call("Read", &(NAMESPACE, KEY)).await.ok()?,
        };
        number(&value).and_then(of_portal)
    }

    pub(super) async fn follow(told: &impl Fn(Option<egui::Theme>)) -> zbus::Result<()> {
        let connection = zbus::Connection::session().await?;
        // Before it is read: a change that comes at once is not missed.
        let mut signals = zbus::MessageStream::for_match_rule(
            zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .path(PATH)?
                .interface(INTERFACE)?
                .member("SettingChanged")?
                .build(),
            &connection,
            None,
        )
        .await?;
        told(read(&connection).await);
        while let Some(message) = next(&mut signals).await {
            let message = message?;
            let Ok((namespace, key, value)) =
                message.body().deserialize::<(String, String, OwnedValue)>()
            else {
                continue;
            };
            if let Some(scheme) = changed(&namespace, &key, &value) {
                told(scheme);
            }
        }
        Ok(())
    }

    /// What a `SettingChanged` says of the light or dark: `None` for
    /// another setting.
    pub(super) fn changed(
        namespace: &str,
        key: &str,
        value: &Value<'_>,
    ) -> Option<Option<egui::Theme>> {
        (namespace == NAMESPACE && key == KEY).then(|| number(value).and_then(of_portal))
    }

    /// The number in `value`, which `Read` wraps in a second variant.
    pub(super) fn number(value: &Value<'_>) -> Option<u32> {
        match value {
            Value::U32(number) => Some(*number),
            Value::Value(inner) => number(inner),
            _ => None,
        }
    }

    /// The stream's next item.
    async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
        std::future::poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_names_dark_or_light_or_neither() {
        assert_eq!(of_portal(1), Some(egui::Theme::Dark));
        assert_eq!(of_portal(2), Some(egui::Theme::Light));
        // No preference, and a value the portal may add later.
        assert_eq!(of_portal(0), None);
        assert_eq!(of_portal(3), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_change_of_the_color_scheme_is_read_through_either_wrapping() {
        use zbus::zvariant::Value;
        let light = Value::from(2u32);
        let wrapped = Value::Value(Box::new(Value::from(1u32)));
        assert_eq!(
            portal::changed(NAMESPACE, KEY, &light),
            Some(Some(egui::Theme::Light))
        );
        assert_eq!(
            portal::changed(NAMESPACE, KEY, &wrapped),
            Some(Some(egui::Theme::Dark))
        );
        assert_eq!(
            portal::changed(NAMESPACE, KEY, &Value::from(0u32)),
            Some(None)
        );
        // Not a number: the desktop names neither.
        assert_eq!(
            portal::changed(NAMESPACE, KEY, &Value::from("prefer-dark")),
            Some(None)
        );
        // Another setting says nothing of it.
        assert_eq!(portal::changed(NAMESPACE, "accent-color", &light), None);
        assert_eq!(
            portal::changed("org.gnome.desktop.interface", KEY, &light),
            None
        );
    }

    /// On a desktop session with a portal that serves the key (GNOME, KDE,
    /// Omarchy's GTK portal): run by hand, as the native keyring's test.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a desktop session's portal"]
    fn the_desktop_portal_says_light_or_dark() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let scheme = runtime.block_on(read());
        assert!(scheme.is_some(), "the portal named neither");
    }
}
