use std::{fs, io, path::PathBuf, time::Duration};

use gpui_icons::LucideIcon;
use gpui_kit::{
    component::{
        Disableable, Icon, Sizable,
        button::ButtonVariants,
        input::Input,
        scroll::Scrollbar,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    i18n::{Language, UiError, message},
    projects::Project,
    settings::SettingsPage,
    theme::colors,
    ui::action_button,
    workspace::Workspace,
};

const PALETTE: [u32; 7] = [
    0xe55760, 0xf18743, 0xe9ba43, 0x41b878, 0x25a8a8, 0x9671e6, 0xd95e9d,
];
// Stored glyph indices remain stable across upgrades.
const GLYPHS: [LucideIcon; 22] = [
    LucideIcon::Folder,
    LucideIcon::Code,
    LucideIcon::Terminal,
    LucideIcon::Layers,
    LucideIcon::Star,
    LucideIcon::Zap,
    LucideIcon::Bot,
    LucideIcon::Package,
    LucideIcon::Database,
    LucideIcon::Globe,
    LucideIcon::Server,
    LucideIcon::Cpu,
    LucideIcon::Braces,
    LucideIcon::Rocket,
    LucideIcon::Wrench,
    LucideIcon::Briefcase,
    LucideIcon::Building,
    LucideIcon::Palette,
    LucideIcon::Gauge,
    LucideIcon::Shapes,
    LucideIcon::Sparkles,
    LucideIcon::Box,
];
const GLYPH_ROWS: [[usize; 10]; 2] = [
    [0, 1, 2, 6, 7, 8, 9, 10, 11, 3],
    [12, 13, 14, 15, 16, 17, 18, 20, 19, 21],
];

#[derive(Default)]
struct GithubAvatars(std::collections::HashMap<Uuid, PathBuf>);
impl Global for GithubAvatars {}

pub(crate) fn watch_github_avatars(window: &Window, cx: &mut Context<Workspace>) {
    cx.set_global(GithubAvatars::default());
    cx.spawn_in(window, async move |workspace, cx| {
        let mut checked = std::collections::HashSet::new();
        loop {
            let Ok(projects) = workspace.update_in(cx, |this, _, _| this.projects.clone()) else {
                break;
            };
            checked.retain(|id| {
                projects
                    .iter()
                    .any(|project| project.id == *id && project.identity.icon.is_none())
            });
            for project in projects
                .into_iter()
                .filter(|project| project.identity.icon.is_none())
            {
                let id = project.id;
                if !checked.insert(id) {
                    continue;
                }
                let path = cx
                    .background_spawn(async move { cached_github_avatar(&project) })
                    .await;
                if workspace
                    .update_in(cx, |_, _, cx| {
                        cx.update_global::<GithubAvatars, _>(|avatars, _| {
                            avatars.0.remove(&id);
                            if let Some(path) = path {
                                avatars.0.insert(id, path);
                            }
                        });
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
        }
    })
    .detach();
}

fn cached_github_avatar(project: &Project) -> Option<PathBuf> {
    let remote = github_remote(project);
    let owner = github_owner(&remote)?.to_ascii_lowercase();
    let directory = crate::platform::data_dir().ok()?.join("github-avatars");
    let path = directory.join(format!("{owner}.png"));
    if !path.is_file() {
        let bytes = fetch_owner_avatar(&owner).ok()?;
        crate::platform::create_data_dir(&directory).ok()?;
        crate::accounts::write_atomic(&path, &bytes).ok()?;
    }
    Some(path)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Identity {
    color: Option<u32>,
    pub(crate) icon: Option<ProjectIcon>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) enum ProjectIcon {
    Letters,
    Glyph(u8),
    Emoji(String),
    Photo(Uuid),
}

#[derive(Clone)]
pub(crate) enum Change {
    Name(String),
    Color(Option<u32>),
    Icon(Option<ProjectIcon>),
    Photo(Vec<u8>),
    Hidden(bool),
    Remove,
}

impl Change {
    pub(crate) fn apply(
        self,
        directory: &std::path::Path,
        projects: &mut Vec<Project>,
        index: usize,
    ) -> io::Result<Option<Uuid>> {
        let project = &mut projects[index];
        match self {
            Self::Name(name) => {
                if name.trim().is_empty() {
                    return Err(crate::i18n::io_message(
                        io::ErrorKind::InvalidInput,
                        "projectNameRequired",
                    ));
                }
                project.name = name;
            }
            Self::Color(color) => project.identity.color = color,
            Self::Icon(icon) => project.identity.icon = icon,
            Self::Photo(bytes) => {
                let id = Uuid::new_v4();
                let path = photo_path_in(directory, project.id, id);
                crate::platform::create_data_dir(path.parent().expect("project icon directory"))?;
                crate::accounts::write_atomic(&path, &bytes)?;
                project.identity.icon = Some(ProjectIcon::Photo(id));
                return Ok(Some(id));
            }
            Self::Hidden(hidden) => project.hidden = hidden,
            Self::Remove => {
                projects.remove(index);
            }
        }
        Ok(None)
    }
}

pub(crate) fn photo_path(project: Uuid, photo: Uuid) -> io::Result<PathBuf> {
    Ok(photo_path_in(&crate::platform::data_dir()?, project, photo))
}

pub(crate) fn photo_path_in(directory: &std::path::Path, project: Uuid, photo: Uuid) -> PathBuf {
    directory
        .join("project-icons")
        .join(project.to_string())
        .join(format!("{photo}.png"))
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Letters,
    Avatar,
    Icon,
    Emoji,
}

#[derive(Default)]
pub(crate) struct Editor {
    pub(crate) target: Option<Uuid>,
    pub(crate) projects: Vec<Project>,
    mode: Mode,
    busy: bool,
    error: Option<UiError>,
    github: Option<(Uuid, bool)>,
    pub(crate) emoji_scroll: UniformListScrollHandle,
}

fn github_owner(remote: &str) -> Option<&str> {
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .into_iter()
    .find_map(|prefix| remote.trim().strip_prefix(prefix))?;
    let (owner, repo) = path.split_once('/')?;
    (!owner.is_empty()
        && owner.len() <= 39
        && !repo.is_empty()
        && !repo.contains('/')
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(owner)
}

fn github_remote(project: &Project) -> String {
    crate::git::run(
        &project.primary_checkout,
        &["config", "--get", "remote.origin.url"],
    )
    .ok()
    .and_then(|bytes| String::from_utf8(bytes).ok())
    .unwrap_or_default()
}

fn fetch_avatar(project: &Project) -> Result<Vec<u8>, UiError> {
    let remote = github_remote(project);
    let owner =
        github_owner(&remote).ok_or_else(|| UiError::message("projectAvatarUnavailable"))?;
    fetch_owner_avatar(owner)
}

fn fetch_owner_avatar(owner: &str) -> Result<Vec<u8>, UiError> {
    let result = gpui_pre_reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(gpui_pre_reqwest::redirect::Policy::none())
        .build()
        .and_then(|client| {
            client
                .get(format!(
                    "https://avatars.githubusercontent.com/{owner}?size=128"
                ))
                .send()
        })
        .and_then(|response| response.error_for_status())
        .map_err(|_| UiError::message("projectAvatarUnavailable"))?;
    crate::local_profile::normalize_photo(result)
        .map_err(|_| UiError::message("projectAvatarUnavailable"))
}

fn fetch_favicon(value: &str) -> Result<Vec<u8>, UiError> {
    let unavailable = || UiError::message("projectAvatarUnavailable");
    let value = value.trim();
    let url = if value.contains("://") {
        gpui_pre_reqwest::Url::parse(value)
    } else {
        gpui_pre_reqwest::Url::parse(&format!("https://{value}"))
    }
    .map_err(|_| unavailable())?;
    let domain = url
        .domain()
        .filter(|domain| domain.contains('.'))
        .filter(|_| {
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none()
        })
        .ok_or_else(unavailable)?;
    // Use a fixed HTTPS endpoint so a project cannot make the desktop
    // fetch arbitrary local addresses. Only send the domain, never the URL.
    let response = gpui_pre_reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(gpui_pre_reqwest::redirect::Policy::none())
        .build()
        .and_then(|client| {
            client
                .get("https://t3.gstatic.com/faviconV2")
                .query(&[
                    ("client", "SOCIAL"),
                    ("type", "FAVICON"),
                    ("size", "128"),
                    ("fallback_opts", "TYPE,SIZE,URL"),
                    ("url", &format!("http://{domain}")),
                ])
                .send()
        })
        .and_then(|response| response.error_for_status())
        .map_err(|_| unavailable())?;
    crate::local_profile::normalize_photo(response).map_err(|_| unavailable())
}

fn emoji_catalog() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("../assets/emoji/names.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
}

fn search_emojis(query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.to_lowercase();
    let words = query
        .split(|c: char| c.is_whitespace() || c == '_' || c == ':')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    emoji_catalog()
        .filter(|(emoji, name)| {
            if words.is_empty() || *emoji == query.trim() {
                return true;
            }
            let name = name.to_lowercase();
            words.iter().all(|word| name.contains(word))
        })
        .collect()
}

fn emoji_glyph(emoji: impl Into<SharedString>) -> Div {
    div()
        .when(cfg!(windows), |glyph| glyph.font_family("Segoe UI Emoji"))
        .when(cfg!(target_os = "macos"), |glyph| {
            glyph.font_family("Apple Color Emoji")
        })
        .child(emoji.into())
}

pub(crate) fn badge(project: &Project, size: Rems, cx: &App) -> impl IntoElement {
    let color = project.identity.color.unwrap_or(colors(cx).muted);
    let fallback = move || {
        Icon::default()
            .path(LucideIcon::Folder.asset_path())
            .size(size * 0.68)
            .into_any_element()
    };
    let photo_path = match &project.identity.icon {
        Some(ProjectIcon::Photo(id)) => photo_path(project.id, *id).ok(),
        None => cx
            .try_global::<GithubAvatars>()
            .and_then(|avatars| avatars.0.get(&project.id))
            .cloned(),
        _ => None,
    };
    let tinted =
        photo_path.is_none() && !matches!(&project.identity.icon, Some(ProjectIcon::Emoji(_)));
    let photo = |path| {
        img(path)
            .size_full()
            .rounded(size * 0.25)
            .object_fit(ObjectFit::Cover)
            .with_fallback(fallback)
            .into_any_element()
    };
    let content = match &project.identity.icon {
        Some(ProjectIcon::Letters) => {
            let letters: String = project
                .name
                .split(|c: char| !c.is_alphanumeric())
                .filter_map(|word| word.chars().next())
                .take(2)
                .flat_map(char::to_uppercase)
                .collect();
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(letters)
                .into_any_element()
        }
        Some(ProjectIcon::Emoji(emoji)) => emoji_glyph(emoji.clone()).into_any_element(),
        Some(ProjectIcon::Glyph(index)) => Icon::default()
            .path(
                GLYPHS
                    .get(*index as usize)
                    .unwrap_or(&LucideIcon::Folder)
                    .asset_path(),
            )
            .size(size * 0.68)
            .into_any_element(),
        Some(ProjectIcon::Photo(_)) | None => photo_path.map_or_else(fallback, photo),
    };
    div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .overflow_hidden()
        .bg(if tinted {
            Hsla::from(rgb(color)).opacity(0.18)
        } else {
            rgb(colors(cx).surface).into()
        })
        .text_color(rgb(color))
        .text_size(size * 0.64)
        .child(content)
}

impl Workspace {
    pub(crate) fn load_project_settings(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async { crate::projects::list_all() })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if !this.project_identity.busy {
                    match result {
                        Ok(projects) => this.project_identity.projects = projects,
                        Err(error) => this.project_identity.error = Some(error.into()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_project_settings(
        &mut self,
        project: &Project,
        icon: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_identity.target = Some(project.id);
        if !self
            .project_identity
            .projects
            .iter()
            .any(|item| item.id == project.id)
        {
            self.project_identity.projects.push(project.clone());
        }
        self.project_identity.error = None;
        self.project_identity.github = None;
        self.project_identity.mode = match (&project.identity.icon, icon) {
            (Some(ProjectIcon::Photo(_)), _) => Mode::Avatar,
            (Some(ProjectIcon::Glyph(_)), _) => Mode::Icon,
            (Some(ProjectIcon::Emoji(_)), _) => Mode::Emoji,
            (_, true) => Mode::Avatar,
            _ => Mode::Letters,
        };
        for (input, value) in
            self.project_identity_inputs
                .iter()
                .zip([project.name.as_str(), "", ""])
        {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.project_identity_inputs[1].update(cx, |input, cx| {
            input.set_placeholder("example.com", window, cx);
        });
        self.project_identity_inputs[2].update(cx, |input, cx| {
            input.set_placeholder(
                message!(
                    Language::resolve(self.layout.language),
                    "projectSearchEmoji"
                ),
                window,
                cx,
            );
        });
        self.show_settings_page(SettingsPage::Projects, window, cx);
        let project = project.clone();
        cx.spawn_in(window, async move |this, cx| {
            let id = project.id;
            let available = cx
                .background_spawn(async move { github_owner(&github_remote(&project)).is_some() })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.project_identity.target == Some(id) {
                    this.project_identity.github = Some((id, available));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn change_project_identity(
        &mut self,
        id: Uuid,
        change: Change,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.run_project_identity_change(id, async move { Ok(Some(change)) }, window, cx);
    }

    fn run_project_identity_change(
        &mut self,
        id: Uuid,
        change: impl Future<Output = Result<Option<Change>, UiError>> + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_identity.busy {
            return;
        }
        self.project_identity.busy = true;
        self.project_identity.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match change.await {
                Ok(Some(change)) => cx
                    .background_spawn(async move { crate::projects::change_identity(id, change) })
                    .await
                    .map(Some)
                    .map_err(UiError::from),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.project_identity.busy = false;
                match result {
                    Ok(Some((all, visible))) => {
                        let removed = !all.iter().any(|project| project.id == id);
                        this.apply_project_visibility(id, visible, removed, window, cx);
                        if removed && this.project_identity.target == Some(id) {
                            this.project_identity.target = None;
                            if this.settings_page == Some(SettingsPage::Projects) {
                                this.settings_page = Some(SettingsPage::General);
                            }
                        }
                        this.project_identity.projects = all;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        if this.settings_page == Some(SettingsPage::Projects) {
                            this.project_identity.error = Some(error);
                        } else {
                            this.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_project_photo(&mut self, id: Uuid, window: &Window, cx: &mut Context<Self>) {
        if self.project_identity.busy {
            return;
        }
        let language = Language::resolve(self.layout.language);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(message!(language, "projectChooseImage").into()),
        });
        let executor = cx.background_executor().clone();
        self.run_project_identity_change(
            id,
            async move {
                let paths = picker
                    .await
                    .map_err(|_| UiError::message("projectAvatarUnavailable"))?
                    .map_err(|_| UiError::message("projectAvatarUnavailable"))?;
                let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                executor
                    .spawn(async move {
                        let file = fs::File::open(path).map_err(UiError::from)?;
                        let bytes = crate::local_profile::normalize_photo(file)
                            .map_err(|error| UiError::External(error.localized(language)))?;
                        Ok(Some(Change::Photo(bytes)))
                    })
                    .await
            },
            window,
            cx,
        );
    }

    pub(crate) fn confirm_remove_project(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = Language::resolve(self.layout.language);
        let title = message!(language, "projectRemove");
        let detail = message!(language, "projectRemoveDetail");
        let cancel = message!(language, "cancel");
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(&detail),
            &[title.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.change_project_identity(id, Change::Remove, window, cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn hide_project_from_sidebar(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_project_identity(id, Change::Hidden(true), window, cx);
    }

    pub(crate) fn project_settings_name(&self) -> Option<&str> {
        self.project_identity
            .projects
            .iter()
            .find(|project| Some(project.id) == self.project_identity.target)
            .map(|project| project.name.as_str())
    }

    pub(crate) fn project_identity_settings(&self, cx: &Context<Self>) -> impl IntoElement {
        let language = Language::resolve(self.layout.language);
        let editor = &self.project_identity;
        let mut body = div()
            .w_full()
            .max_w(rems(44.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_4();
        if let Some(project) = editor
            .projects
            .iter()
            .find(|project| Some(project.id) == editor.target)
        {
            body = body.child(self.project_identity_form(project, cx));
        }
        body.children(editor.error.iter().map(|error| {
            div()
                .text_sm()
                .text_color(rgb(colors(cx).error))
                .child(error.localized(language))
        }))
    }

    fn project_emoji_picker(&self, project: &Project, cx: &Context<Self>) -> impl IntoElement {
        const COLUMNS: usize = 8;
        let language = Language::resolve(self.layout.language);
        let query = self.project_identity_inputs[2].read(cx).value();
        let matches = search_emojis(query.as_ref());
        let empty = matches.is_empty();
        let selected = match &project.identity.icon {
            Some(ProjectIcon::Emoji(value)) => Some(value.clone()),
            _ => None,
        };
        let checked = selected.clone();
        let project_id = project.id;
        let busy = self.project_identity.busy;
        let workspace = cx.entity().downgrade();
        let theme = colors(cx);
        let hover = rgb(theme.border);
        let grid = uniform_list(
            "project-emoji-grid",
            matches.len().div_ceil(COLUMNS),
            move |range, _, _| {
                range
                    .map(|row| {
                        let start = row * COLUMNS;
                        let end = (start + COLUMNS).min(matches.len());
                        div()
                            .flex()
                            .w_full()
                            .h_9()
                            .children(matches[start..end].iter().map(|&(emoji, name)| {
                                let workspace = workspace.clone();
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .child(
                                        action_button(SharedString::from(emoji))
                                            .ghost()
                                            .w_full()
                                            .h_full()
                                            .px_0()
                                            .cursor_pointer()
                                            .when(checked.as_deref() == Some(emoji), |button| {
                                                button.bg(hover)
                                            })
                                            .disabled(busy)
                                            .child(emoji_glyph(emoji).text_lg())
                                            .tooltip(name)
                                            .on_click(move |_, window, cx| {
                                                let _ = workspace.update(cx, |this, cx| {
                                                    this.change_project_identity(
                                                        project_id,
                                                        Change::Icon(Some(ProjectIcon::Emoji(
                                                            emoji.into(),
                                                        ))),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                            }))
                            .children((end..start + COLUMNS).map(|_| div().flex_1().min_w_0()))
                    })
                    .collect()
            },
        )
        .track_scroll(&self.project_identity.emoji_scroll)
        .h(rems(15.75))
        .w_full();
        let selected_name = selected.as_deref().and_then(|value| {
            emoji_catalog().find_map(|(emoji, name)| (emoji == value).then_some(name))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme.border))
            .child(
                div().p_2().child(
                    Input::new(&self.project_identity_inputs[2])
                        .aria_label(message!(language, "projectSearchEmoji"))
                        .prefix(
                            Icon::default()
                                .path(LucideIcon::Search.asset_path())
                                .small(),
                        ),
                ),
            )
            .when_else(
                empty,
                |picker| {
                    picker.child(
                        div()
                            .h(rems(15.75))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(theme.muted))
                            .child(message!(language, "projectNoEmojis")),
                    )
                },
                |picker| {
                    picker.child(
                        div()
                            .relative()
                            .w_full()
                            .pr(Scrollbar::width())
                            // The grid handles the wheel first. Keep the settings page still at either edge.
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .child(grid)
                            .child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(Scrollbar::width())
                                    .child(Scrollbar::vertical(
                                        &self.project_identity.emoji_scroll,
                                    )),
                            ),
                    )
                },
            )
            .children(selected.map(|emoji| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(emoji_glyph(emoji))
                    .children(selected_name.map(|name| div().text_sm().child(name)))
            }))
    }

    fn project_identity_form(&self, project: &Project, cx: &Context<Self>) -> impl IntoElement {
        let l = Language::resolve(self.layout.language);
        let id = project.id;
        let busy = self.project_identity.busy;
        let mode = self.project_identity.mode;
        let card = || {
            div()
                .rounded_lg()
                .border_1()
                .border_color(rgb(colors(cx).border))
                .bg(rgb(colors(cx).surface))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
        };
        let save = |button_id, label: String, change: Change| {
            action_button(button_id)
                .outline()
                .disabled(busy)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_project_identity(id, change.clone(), window, cx);
                }))
        };
        let tabs = [
            (Mode::Letters, "projectIconLetters"),
            (Mode::Avatar, "projectIconAvatar"),
            (Mode::Icon, "projectIconGlyph"),
            (Mode::Emoji, "projectIconEmoji"),
        ];
        let colors_row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(save(
                "project-default-color",
                message!(l, "projectDefaultColor"),
                Change::Color(None),
            ))
            .children(PALETTE.into_iter().map(|color| {
                let label = format!("#{color:06X}");
                div()
                    .id(SharedString::from(label.clone()))
                    .size_6()
                    .rounded_md()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgb(if project.identity.color == Some(color) {
                        colors(cx).text
                    } else {
                        color
                    }))
                    .cursor_pointer()
                    .child(div().size_full())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_project_identity(id, Change::Color(Some(color)), window, cx);
                    }))
            }));
        let icon_options = match mode {
            Mode::Letters => save(
                "project-use-letters",
                message!(l, "projectIconLetters"),
                Change::Icon(Some(ProjectIcon::Letters)),
            )
            .into_any_element(),
            Mode::Avatar => {
                let github = project.clone();
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                action_button("project-use-github-avatar")
                                    .outline()
                                    .disabled(
                                        busy || self.project_identity.github != Some((id, true)),
                                    )
                                    .label(message!(l, "projectUseGithubAvatar"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let project = github.clone();
                                        let job = cx.background_spawn(async move {
                                            fetch_avatar(&project)
                                                .map(|image| Some(Change::Photo(image)))
                                        });
                                        this.run_project_identity_change(id, job, window, cx);
                                    })),
                            )
                            .child(
                                action_button("project-upload-photo")
                                    .outline()
                                    .disabled(busy)
                                    .icon(Icon::default().path(LucideIcon::Image.asset_path()))
                                    .label(message!(l, "projectChooseImage"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.import_project_photo(id, window, cx)
                                    })),
                            ),
                    )
                    .when(self.project_identity.github == Some((id, false)), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(colors(cx).muted))
                                .child(message!(l, "projectAvatarRequiresGithub")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.project_identity_inputs[1])
                                        .aria_label(message!(l, "projectFavicon")),
                                ),
                            )
                            .child(
                                action_button("project-fetch-favicon")
                                    .outline()
                                    .disabled(busy)
                                    .icon(Icon::default().path(LucideIcon::Link.asset_path()))
                                    .label(message!(l, "projectFavicon"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let value = this.project_identity_inputs[1]
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        let job = cx.background_spawn(async move {
                                            fetch_favicon(&value)
                                                .map(|image| Some(Change::Photo(image)))
                                        });
                                        this.run_project_identity_change(id, job, window, cx);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            Mode::Icon => div()
                .flex()
                .flex_col()
                .w_full()
                .gap_1()
                .children(GLYPH_ROWS.into_iter().map(|row| {
                    div().flex().w_full().children(row.into_iter().map(|index| {
                        let selected =
                            project.identity.icon == Some(ProjectIcon::Glyph(index as u8));
                        div().flex_1().min_w_0().flex().justify_center().child(
                            action_button(("project-glyph", index))
                                .ghost()
                                .when(selected, |button| button.outline())
                                .disabled(busy)
                                .icon(Icon::default().path(GLYPHS[index].asset_path()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.change_project_identity(
                                        id,
                                        Change::Icon(Some(ProjectIcon::Glyph(index as u8))),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    }))
                }))
                .into_any_element(),
            Mode::Emoji => self.project_emoji_picker(project, cx).into_any_element(),
        };
        let hidden = project.hidden;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                action_button("project-back")
                    .ghost()
                    .self_start()
                    .label(project.name.clone())
                    .icon(Icon::default().path(LucideIcon::ChevronLeft.asset_path()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.project_identity.target = None;
                        this.show_settings_page(SettingsPage::General, window, cx);
                    })),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(l, "projectIdentity")),
            )
            .child(
                card()
                    .child(div().child(message!(l, "projectDisplayName")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&self.project_identity_inputs[0])
                                        .aria_label(message!(l, "projectDisplayName")),
                                ),
                            )
                            .child(
                                action_button("project-save-name")
                                    .outline()
                                    .disabled(busy)
                                    .label(message!(l, "save"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let name = this.project_identity_inputs[0]
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_owned();
                                        this.change_project_identity(
                                            id,
                                            Change::Name(name),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(badge(project, rems(2.5), cx))
                            .child(div().flex_1().child(message!(l, "projectIcon")))
                            .child(save(
                                "project-reset-icon",
                                message!(l, "projectResetIcon"),
                                Change::Icon(None),
                            )),
                    )
                    .child(div().child(message!(l, "projectIconColor")))
                    .child(colors_row)
                    .child(
                        TabBar::new("project-icon-tabs")
                            .underline()
                            .small()
                            .last_empty_space(div())
                            .children(tabs.map(|(_, label)| {
                                Tab::new()
                                    .label(crate::i18n::translate(l, label, None))
                                    .cursor_pointer()
                            }))
                            .selected_index(
                                tabs.iter()
                                    .position(|(tab, _)| *tab == mode)
                                    .unwrap_or_default(),
                            )
                            .on_click(cx.listener(move |this, index: &usize, _, cx| {
                                if let Some((tab, _)) = tabs.get(*index) {
                                    this.project_identity.mode = *tab;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(icon_options),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message!(l, "projectSidebar")),
            )
            .child(
                card().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(message!(l, "hideFromSidebar"))
                        .child(
                            gpui_kit::component::switch::Switch::new("project-hide-switch")
                                .checked(hidden)
                                .disabled(busy)
                                .on_change(cx.listener(move |this, checked: &bool, window, cx| {
                                    this.change_project_identity(
                                        id,
                                        Change::Hidden(*checked),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{github_owner, search_emojis};

    #[test]
    fn emoji_search_matches_names_shortcodes_and_complete_sequences() {
        assert_eq!(search_emojis("")[0].0, "😀");
        assert!(
            search_emojis(":GRINNING_FACE:")
                .iter()
                .any(|(emoji, _)| *emoji == "😀")
        );
        assert!(
            search_emojis("woman technologist")
                .iter()
                .any(|(emoji, _)| *emoji == "👩‍💻")
        );
        assert_eq!(search_emojis("👩‍💻"), vec![("👩‍💻", "woman technologist")]);
        assert!(search_emojis("no matching emoji for this search").is_empty());
    }

    #[test]
    fn only_github_repository_remotes_supply_an_avatar_owner() {
        assert_eq!(
            github_owner("https://github.com/owner/repo.git"),
            Some("owner")
        );
        assert_eq!(
            github_owner("git@github.com:some-org/repo.git"),
            Some("some-org")
        );
        assert_eq!(github_owner("ssh://git@github.com/org/repo"), Some("org"));
        assert_eq!(
            github_owner("https://github.com.evil.invalid/org/repo"),
            None
        );
        assert_eq!(github_owner("https://github.com/../repo"), None);
        assert_eq!(github_owner("C:/org/repo"), None);
    }
}
