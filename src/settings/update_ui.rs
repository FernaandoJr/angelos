use super::{Workspace, section, setting_row};
use crate::{
    i18n::translate,
    theme::{colors, spacing},
    updates::{self, UpdateCheck, UpdateCheckSource},
};
use gpui_kit::{
    component::{Disableable, Sizable, button::ButtonVariants},
    prelude::FluentBuilder,
    *,
};

impl Workspace {
    pub(super) fn updates_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = crate::i18n::Language::resolve(self.layout.language);
        let preview = crate::preview::data().is_some();
        let (message, color) = match &self.update_check {
            UpdateCheck::Ready if preview => (
                crate::i18n::message!(language, "previewUpdatesDisabled"),
                colors(cx).muted,
            ),
            UpdateCheck::Ready => (
                crate::i18n::message!(language, "updatesHelp"),
                colors(cx).muted,
            ),
            UpdateCheck::Checking => (
                crate::i18n::message!(language, "checkingGitHub"),
                colors(cx).muted,
            ),
            UpdateCheck::Current => (
                crate::i18n::message!(language, "upToDate"),
                colors(cx).muted,
            ),
            UpdateCheck::Available(release) => (
                crate::i18n::message!(
                    language,
                    "versionAvailable",
                    version = release.tag_name.as_str()
                ),
                colors(cx).text,
            ),
            UpdateCheck::Failed(error) => (
                crate::i18n::translate(language, error, None),
                colors(cx).error,
            ),
        };
        let checking = matches!(self.update_check, UpdateCheck::Checking)
            || !matches!(self.update_transfer, updates::Transfer::Idle);
        let can_download = matches!((&self.update_check, self.update_target),
            (UpdateCheck::Available(release), Some(target)) if release.package(target).is_some());
        let action = match &self.update_transfer {
            updates::Transfer::Idle if can_download => Some(
                crate::ui::action_button("download-update")
                    .primary()
                    .label(translate(language, "updateDownload", None))
                    .on_click(cx.listener(|this, _, window, cx| this.download_update(window, cx)))
                    .into_any_element(),
            ),
            updates::Transfer::Downloading(progress) => {
                use std::sync::atomic::Ordering;
                let progress = progress.clone();
                let percent =
                    (progress.received.load(Ordering::Relaxed) * 100 / progress.total).min(100);
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(crate::i18n::message!(
                            language,
                            "updateDownloading",
                            percent = percent
                        ))
                        .child(
                            crate::ui::action_button("cancel-update-download")
                                .small()
                                .label(translate(language, "cancel", None))
                                .disabled(progress.cancelled.load(Ordering::Relaxed))
                                .on_click(move |_, window, _| {
                                    progress.cancelled.store(true, Ordering::Relaxed);
                                    window.refresh();
                                }),
                        )
                        .into_any_element(),
                )
            }
            updates::Transfer::Ready(_) => Some(
                crate::ui::action_button("install-update")
                    .primary()
                    .label(translate(language, "updateInstall", None))
                    .on_click(cx.listener(|this, _, window, cx| this.install_update(window, cx)))
                    .into_any_element(),
            ),
            updates::Transfer::Installing => Some(
                div()
                    .child(translate(language, "updateInstalling", None))
                    .into_any_element(),
            ),
            _ => None,
        };
        section(crate::i18n::message!(language, "angelosUpdates"))
            .child(
                setting_row(
                    cx,
                    crate::i18n::message!(language, "installedVersion"),
                    updates::INSTALLED,
                )
                .child(
                    crate::ui::action_button("check-for-updates")
                        .label(crate::i18n::message!(language, "checkForUpdates"))
                        .small()
                        .disabled(preview || checking)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.check_updates(UpdateCheckSource::Settings, window, cx)
                        })),
                ),
            )
            .child(
                div()
                    .p(spacing::PANEL_INSET)
                    .text_sm()
                    .text_color(rgb(color))
                    .child(message),
            )
            .when_some(self.update_feedback, |section, error| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(colors(cx).error))
                        .child(translate(language, error, None)),
                )
            })
            .when_some(
                match &self.update_check {
                    UpdateCheck::Available(release) => Some(release.notes_url()),
                    _ => None,
                },
                |section, url| {
                    section.child(
                        div()
                            .p(spacing::PANEL_INSET)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .children(action)
                            .child(
                                crate::ui::action_button("open-update-release")
                                    .label(crate::i18n::message!(language, "viewRelease"))
                                    .small()
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            ),
                    )
                },
            )
    }
}
