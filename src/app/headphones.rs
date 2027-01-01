//! Equaliser profiles for headphones: the dialog that finds them in AutoEq's
//! collection, and those that come from a file.

use std::time::Instant;

use symphh_engine::autoeq::{self, Headphones, Profile};

use super::equaliser::pill;
use super::*;
use crate::equal::{self, Curve};

/// How many headphones are shown for what was typed.
const MOST: usize = 60;
/// A profile is a few lines. Whatever is larger than this is something else.
const LARGEST_FILE: u64 = 1024 * 1024;

/// The dialog that finds headphones.
pub(super) struct Finder {
    /// Tells it from one that was opened before: what that asked for may
    /// still arrive.
    opened: Instant,
    list: List,
    /// Those that what was typed can mean, by their place in the list.
    found: Vec<usize>,
    /// The headphones whose profile is on its way.
    wanted: Option<usize>,
    /// Why a profile did not arrive.
    failed: Option<String>,
    scroll: ScrollHandle,
}

enum List {
    Fetching,
    Failed(String),
    Here(Rc<Vec<Headphones>>),
}

impl Shell {
    fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.equaliser.finder = Some(Finder {
            opened: Instant::now(),
            list: List::Fetching,
            found: Vec::new(),
            wanted: None,
            failed: None,
            scroll: ScrollHandle::new(),
        });
        self.equaliser.find.update(cx, |find, cx| {
            find.set_value("", window, cx);
            find.focus(window, cx);
        });
        self.fetch_headphones(cx);
    }

    /// False when it was not open.
    pub(super) fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.equaliser.finder.take().is_some();
        if open {
            self.focus.focus(window, cx);
            cx.notify();
        }
        open
    }

    fn fetch_headphones(&mut self, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.equaliser.finder else { return };
        finder.list = List::Fetching;
        let opened = finder.opened;
        let asked = cx.background_executor().spawn(async { autoeq::headphones() });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                let Some(finder) = this.equaliser.finder.as_mut().filter(|finder| finder.opened == opened) else { return };
                finder.list = match answer {
                    Ok(all) => List::Here(Rc::new(all)),
                    Err(err) => {
                        log::warn!("fetching AutoEq's list: {err:#}");
                        List::Failed("The list could not be fetched. Is this computer online?".into())
                    }
                };
                this.search_headphones(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Find what is typed in the dialog's field.
    pub(super) fn search_headphones(&mut self, cx: &mut Context<Self>) {
        let said = self.equaliser.find.read(cx).value();
        let Some(finder) = &mut self.equaliser.finder else { return };
        if let List::Here(all) = &finder.list {
            finder.found = autoeq::find(all, &said, MOST);
        }
        finder.failed = None;
        finder.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// Enter in the field takes the first that was found.
    pub(super) fn pick_first_headphones(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&first) = self.equaliser.finder.as_ref().and_then(|finder| finder.found.first()) {
            self.pick_headphones(first, window, cx);
        }
    }

    fn pick_headphones(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.equaliser.finder else { return };
        let List::Here(all) = &finder.list else { return };
        let Some(picked) = all.get(n).cloned() else { return };
        (finder.wanted, finder.failed) = (Some(n), None);
        let opened = finder.opened;
        let asked = {
            let picked = picked.clone();
            cx.background_executor().spawn(async move { autoeq::profile(&picked) })
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            this.update_in(cx, |this, window, cx| {
                // The dialog was closed, or others were picked meanwhile.
                let waits = |finder: &&mut Finder| finder.opened == opened && finder.wanted == Some(n);
                let Some(finder) = this.equaliser.finder.as_mut().filter(waits) else { return };
                match answer {
                    Ok(profile) => {
                        this.close_finder(window, cx);
                        this.use_profile(profile, picked.name, window, cx);
                    }
                    Err(err) => {
                        log::warn!("fetching a profile: {err:#}");
                        finder.wanted = None;
                        finder.failed = Some(format!("The profile for {} could not be fetched.", picked.name));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Set the equaliser to a profile, and keep it under this name.
    fn use_profile(&mut self, profile: Profile, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Profile { preamp, mut bands } = profile;
        bands.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        let curve = Curve { name, gains: [0.; 10], bands, preamp: Some(preamp) };
        self.use_curve(&curve, window, cx);
        self.keep_curve(curve);
    }

    fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match paths.await {
                Ok(Ok(paths)) => paths,
                Ok(Err(err)) => {
                    log::warn!("asking for a file: {err:#}");
                    this.update(cx, |this, cx| {
                        this.notice = Some("The system's file chooser did not open.".into());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
                Err(_) => return,
            };
            let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else { return };
            let name = equal::name_of_file(&path.file_stem().unwrap_or_default().to_string_lossy());
            let read = cx.background_executor().spawn(async move { read_profile(&path) }).await;
            this.update_in(cx, |this, window, cx| {
                match read {
                    Ok(Some(profile)) => this.use_profile(profile, name, window, cx),
                    Ok(None) => this.notice = Some("There is no equaliser profile in this file.".into()),
                    Err(err) => this.notice = Some(format!("Could not read the file: {err}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn headphone_settings(&self, p: Palette, cx: &mut Context<Self>) -> SettingsCard {
        let made = setting_row(
            "Made for your headphones",
            "Thousands of measured headphones from AutoEq, or a file for Equalizer APO.",
            h_flex()
                .flex_none()
                .gap_2()
                .child(
                    pill("profile-file")
                        .outline()
                        .icon(Icon::new(Lucide::FolderOpen))
                        .label("Open a file")
                        .on_click(cx.listener(|this, _, window, cx| this.open_profile(window, cx))),
                )
                .child(
                    pill("profile-find")
                        .primary()
                        .icon(Icon::new(Lucide::Headphones))
                        .label("Find your headphones")
                        .on_click(cx.listener(|this, _, window, cx| this.open_finder(window, cx))),
                ),
            p,
        )
        .also("find autoeq profile earphones earbuds iem import equalizer apo file");
        let each = self.equaliser.place.as_ref().map(|place| {
            setting_row(
                "A curve for each output",
                format!(
                    "Speakers and headphones each keep their own, and their own bass, treble, balance, width and \
                     crossfeed. Now: {}.",
                    place.name
                ),
                Switch::new("eq-each-output").checked(self.own.each_output).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        this.own.each_output = *on;
                        this.save_own();
                        this.note_output();
                        cx.notify();
                    },
                )),
                p,
            )
            .also("device remember equaliser per output")
        });
        SettingsCard::new("Equaliser", "Headphones").child(made).children(each)
    }

    pub(super) fn finder_dialog(&self, finder: &Finder, p: Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = |text: String| div().text_sm().text_color(p.on_surface_variant).child(text);
        let typed = !self.equaliser.find.read(cx).value().trim().is_empty();
        let inside = match &finder.list {
            List::Fetching => quiet("Fetching the list…".into()),
            List::Failed(why) => v_flex()
                .gap_3()
                .items_start()
                .child(quiet(why.clone()))
                .child(pill("headphones-again").outline().label("Try again").on_click(cx.listener(
                    |this, _, _, cx| this.fetch_headphones(cx),
                ))),
            List::Here(all) if !typed => {
                quiet(format!("Type a name to search {} measurements.", crate::words::thousands(all.len())))
            }
            List::Here(_) if finder.found.is_empty() => quiet("None with that name. Try the model alone.".into()),
            List::Here(all) => v_flex().children(finder.found.iter().enumerate().map(|(row, &n)| {
                let one = &all[n];
                let by = match finder.wanted == Some(n) {
                    true => "Fetching the profile…".to_string(),
                    false => format!("Measured by {}", one.by),
                };
                v_flex()
                    .id(("headphones", n))
                    .flex_none()
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .cursor_pointer()
                    // Enter takes the first.
                    .when(row == 0, |first| first.bg(p.hover()))
                    .hover(|one| one.bg(p.hover()))
                    .child(div().truncate().child(one.name.clone()))
                    .child(div().text_xs().text_color(p.on_surface_variant).truncate().child(by))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick_headphones(n, window, cx)))
            })),
        };
        div()
            .id("finder-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.5))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_finder(window, cx);
            }))
            .child(
                v_flex()
                    .id("finder-card")
                    .w(px(500.))
                    .p_6()
                    .gap_4()
                    .rounded(px(28.))
                    .bg(p.surface_container_high)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, window, cx| {
                        this.close_finder(window, cx);
                    }))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().font_family(DISPLAY_FONT).text_size(px(24.)).child("Find your headphones"))
                            .child(icon_button("finder-close", IconName::Close, "Close (Esc)").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.close_finder(window, cx);
                                },
                            ))),
                    )
                    .child(search_box(&self.equaliser.find, px(452.), p).bg(p.surface_container_low))
                    // As high with few as with many, or the field would move
                    // while one types.
                    .child(
                        div()
                            .id("finder-list")
                            .h(px(310.))
                            .overflow_y_scroll()
                            .track_scroll(&finder.scroll)
                            .child(inside),
                    )
                    .children(finder.failed.clone().map(|why| div().text_sm().text_color(p.error).child(why)))
                    .child(div().text_xs().text_color(p.on_surface_variant).child(
                        "Profiles by AutoEq, Jaakko Pasanen's free project, from measurements by oratory1990, \
                         crinacle, Rtings and others. The list is fetched when you open this.",
                    )),
            )
    }
}

fn read_profile(path: &std::path::Path) -> std::io::Result<Option<Profile>> {
    if std::fs::metadata(path)?.len() > LARGEST_FILE {
        return Ok(None);
    }
    Ok(autoeq::read(&String::from_utf8_lossy(&std::fs::read(path)?)))
}

#[cfg(test)]
mod tests {
    use super::read_profile;

    #[test]
    fn a_profile_is_read_from_a_file_and_nothing_else_is() {
        let file = std::env::temp_dir().join(format!("symphh-profile-{}.txt", std::process::id()));
        let read = |bytes: &[u8]| {
            std::fs::write(&file, bytes).unwrap();
            read_profile(&file).unwrap()
        };
        let profile = read(b"Preamp: -6.3 dB\r\nFilter 1: ON LSC Fc 105 Hz Gain 6.5 dB Q 0.70\r\n").unwrap();
        assert_eq!((profile.preamp, profile.bands.len()), (-6.3, 1));
        assert_eq!(read(b"A letter: no bands"), None);
        assert_eq!(read(&[0xff, 0xfe, 0, 1, 2]), None);
        assert_eq!(read(&vec![b' '; 2 * 1024 * 1024]), None);
        std::fs::remove_file(&file).unwrap();
        assert!(read_profile(&file).is_err());
    }
}
