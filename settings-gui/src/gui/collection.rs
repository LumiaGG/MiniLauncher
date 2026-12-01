use super::*;
use gpui_kit::component::tooltip::Tooltip;
use std::{
    collections::HashSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Collections {
    pub(super) apps: Arc<Vec<(String, String)>>,
    pub(super) unavailable: HashSet<PathBuf>,
    directory_anchors: Vec<ScrollAnchor>,
    duplicate_directory: Option<usize>,
    removed_alias: Option<(String, Value, Instant)>,
}

struct PathEditor {
    input: Entity<InputState>,
    error: Option<String>,
}

impl Render for PathEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child("文件夹路径")
            .child(Input::new(&self.input))
            .when_some(self.error.clone(), |el, error| {
                el.child(error_text(error, cx))
            })
    }
}

struct AliasEditor {
    owner: WeakEntity<Settings>,
    name: Entity<InputState>,
    target: Entity<InputState>,
    filter: Entity<InputState>,
    show_apps: bool,
    browsing: bool,
    name_error: Option<String>,
    target_error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Settings {
    fn directories(&self) -> impl Iterator<Item = &str> {
        self.draft
            .value
            .get("search_paths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    }

    fn aliases(&self) -> toml::Table {
        self.draft
            .value
            .get("aliases")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default()
    }

    fn save_collection(
        &mut self,
        field: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut draft = self.draft.clone();
        draft
            .value
            .as_table_mut()
            .ok_or("配置必须为表")?
            .insert(field.into(), value);
        draft.save(false)?;
        self.draft = draft;
        self.status = "已自动保存".into();
        self.error = None;
        self.build_app_names(cx);
        cx.notify();
        Ok(())
    }

    fn save_directory(
        &mut self,
        replacing: Option<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let text = text.trim();
        let text = text
            .strip_prefix('"')
            .and_then(|path| path.strip_suffix('"'))
            .unwrap_or(text);
        if !Path::new(text).is_absolute() || text.chars().any(char::is_control) {
            return Err("请输入完整的文件夹路径".into());
        }
        let mut directories: Vec<String> = self.directories().map(str::to_owned).collect();
        let path_key = directory_key(text);
        if let Some((index, _)) = directories
            .iter()
            .enumerate()
            .find(|(index, path)| Some(*index) != replacing && directory_key(path) == path_key)
        {
            self.collections.duplicate_directory = Some(index);
            if let Some(anchor) = self.collections.directory_anchors.get(index) {
                anchor.scroll_to(window, cx);
            }
            self.status = "该目录已添加".into();
            cx.notify();
            return Ok(());
        }
        if let Some(index) = replacing {
            *directories.get_mut(index).ok_or("目录已不存在")? = text.into();
        } else {
            directories.push(text.into());
        }
        self.save_directories(directories, cx)
    }

    fn save_directories(
        &mut self,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.save_collection(
            "search_paths",
            Value::Array(paths.into_iter().map(Value::String).collect()),
            cx,
        )?;
        self.collections.duplicate_directory = None;
        Ok(())
    }

    fn choose_directory(
        &mut self,
        replacing: Option<(usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.flush(window, cx) {
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new().set_parent(window);
        if let Some((index, path)) = &replacing {
            if self.directories().nth(*index) != Some(path.as_str()) {
                self.error = Some("扫描目录已变化，请重新选择要更换的目录".into());
                cx.notify();
                return;
            }
            dialog = dialog.set_directory(path);
        }
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let folder = dialog.pick_folder().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Some(folder) = folder {
                    if let Err(error) = this.save_directory(
                        replacing.map(|(index, _)| index),
                        &folder.path().to_string_lossy(),
                        window,
                        cx,
                    ) {
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn paste_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.flush(window, cx) {
            return;
        }
        let editor = cx.new(|cx| PathEditor {
            input: cx.new(|cx| InputState::new(window, cx).placeholder(r"D:\应用")),
            error: None,
        });
        self.busy = true;
        let owner = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let save_owner = owner.clone();
            let close_owner = owner.clone();
            let form = editor.clone();
            dialog
                .confirm()
                .title("粘贴目录路径")
                .width(px(560.))
                .ok_text("添加")
                .cancel_text("取消")
                .child(editor.clone())
                .on_ok(move |_, window, cx| {
                    let text = form.read(cx).input.read(cx).value();
                    let result = save_owner
                        .update(cx, |this, cx| this.save_directory(None, &text, window, cx));
                    if let Ok(Err(error)) = result {
                        form.update(cx, |form, cx| {
                            form.error = Some(error);
                            cx.notify();
                        });
                        return false;
                    }
                    true
                })
                .on_close(move |_, _, cx| {
                    let _ = close_owner.update(cx, |this, cx| {
                        this.busy = false;
                        cx.notify();
                    });
                })
        });
        cx.notify();
    }

    fn edit_alias(
        &mut self,
        original: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.flush(window, cx) {
            return;
        }
        let aliases = self.aliases();
        let initial_name = original.as_deref().unwrap_or("");
        let initial_target = aliases
            .get(initial_name)
            .and_then(Value::as_str)
            .unwrap_or("");
        let owner = cx.entity().clone();
        let editor = cx.new(|cx| {
            let filter = cx.new(|cx| InputState::new(window, cx).placeholder("搜索应用名称或路径"));
            AliasEditor {
                owner: owner.downgrade(),
                name: cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(initial_name.to_owned())
                        .placeholder("例如 note")
                }),
                target: cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(initial_target.to_owned())
                        .placeholder("选择目标或粘贴路径")
                }),
                filter: filter.clone(),
                show_apps: false,
                browsing: false,
                name_error: None,
                target_error: None,
                _subscriptions: vec![
                    cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    }),
                    cx.observe(&owner, |_, _, cx| cx.notify()),
                ],
            }
        });
        self.busy = true;
        let owner = owner.downgrade();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let save_owner = owner.clone();
            let close_owner = owner.clone();
            let form = editor.clone();
            let previous = original.clone();
            dialog
                .confirm()
                .title(if previous.is_some() {
                    "编辑别名"
                } else {
                    "添加别名"
                })
                .width(px(640.))
                .ok_text("保存")
                .cancel_text("取消")
                .child(editor.clone())
                .on_ok(move |_, _, cx| {
                    let editor = form.read(cx);
                    if editor.browsing {
                        return false;
                    }
                    let name = editor.name.read(cx).value().trim().to_string();
                    let target = editor.target.read(cx).value().trim().to_string();
                    let result = save_owner.update(cx, |this, cx| {
                        let mut aliases = this.aliases();
                        let name_error = if name.is_empty() || name.chars().any(char::is_control) {
                            Some("请输入有效的别名")
                        } else if previous.as_deref() != Some(&name)
                            && aliases.keys().any(|key| {
                                Some(key) != previous.as_ref()
                                    && key.to_lowercase() == name.to_lowercase()
                            })
                        {
                            Some("该别名已存在")
                        } else {
                            None
                        };
                        let target_error = (target.is_empty()
                            || target.chars().any(char::is_control))
                        .then_some("请选择目标或粘贴路径");
                        if name_error.is_some() || target_error.is_some() {
                            return (
                                name_error.map(str::to_owned),
                                target_error.map(str::to_owned),
                            );
                        }
                        if let Some(previous) = &previous {
                            aliases.remove(previous);
                        }
                        aliases.insert(name.clone(), Value::String(target.clone()));
                        (
                            None,
                            this.save_collection("aliases", Value::Table(aliases), cx)
                                .err(),
                        )
                    });
                    if let Ok((name_error, target_error)) = result {
                        if name_error.is_some() || target_error.is_some() {
                            form.update(cx, |form, cx| {
                                form.name_error = name_error;
                                form.target_error = target_error;
                                cx.notify();
                            });
                            return false;
                        }
                    }
                    true
                })
                .on_close(move |_, _, cx| {
                    let _ = close_owner.update(cx, |this, cx| {
                        this.busy = false;
                        cx.notify();
                    });
                })
        });
        cx.notify();
    }

    fn remove_alias(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.flush(window, cx) {
            return;
        }
        let mut aliases = self.aliases();
        let Some(target) = aliases.remove(name) else {
            return;
        };
        match self.save_collection("aliases", Value::Table(aliases), cx) {
            Ok(()) => {
                let deadline = Instant::now() + Duration::from_secs(10);
                self.collections.removed_alias = Some((name.into(), target, deadline));
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_secs(10))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this
                            .collections
                            .removed_alias
                            .as_ref()
                            .is_some_and(|entry| entry.2 == deadline)
                        {
                            this.collections.removed_alias = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    fn undo_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.flush(window, cx) {
            return;
        }
        let Some((name, target, _)) = self.collections.removed_alias.clone() else {
            return;
        };
        let mut aliases = self.aliases();
        if aliases
            .keys()
            .any(|key| key.to_lowercase() == name.to_lowercase())
        {
            self.error = Some("该别名已被使用，无法撤销删除".into());
        } else {
            aliases.insert(name, target);
            match self.save_collection("aliases", Value::Table(aliases), cx) {
                Ok(()) => self.collections.removed_alias = None,
                Err(error) => self.error = Some(error),
            }
        }
        cx.notify();
    }

    pub(super) fn collection_sections(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut directories = self.directories().map(str::to_owned).collect::<Vec<_>>();
        let scroll = self.scroll_handle.clone();
        self.collections
            .directory_anchors
            .resize_with(directories.len(), || {
                ScrollAnchor::for_handle(scroll.clone())
            });
        let mut directory_rows = Vec::new();
        for (index, path) in directories.drain(..).enumerate() {
            let duplicate = self.collections.duplicate_directory == Some(index);
            let folder = Path::new(&path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("根目录");
            let description = div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .child(folder.to_owned())
                .when(duplicate, |el| {
                    el.child(Tag::secondary().small().child("已添加"))
                })
                .when(
                    self.collections.unavailable.contains(Path::new(&path)),
                    |el| el.child(Tag::secondary().small().child("暂无法读取")),
                );
            let replace_path = path.clone();
            let remove_path = path.clone();
            directory_rows.push(
                div()
                    .id(("scan-directory", index))
                    .anchor_scroll(Some(self.collections.directory_anchors[index].clone()))
                    .child(
                        collection_row(description, &path, ("scan-path", index), cx)
                            .child(
                                Button::new(("replace-directory", index))
                                    .small()
                                    .ghost()
                                    .label("更换…")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.choose_directory(
                                            Some((index, replace_path.clone())),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new(("remove-directory", index))
                                    .small()
                                    .ghost()
                                    .label("移除")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !this.flush(window, cx) {
                                            return;
                                        }
                                        let mut directories: Vec<String> =
                                            this.directories().map(str::to_owned).collect();
                                        if directories.get(index) != Some(&remove_path) {
                                            this.error = Some(
                                                "扫描目录已变化，请重新选择要移除的目录".into(),
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        directories.remove(index);
                                        if let Err(error) = this.save_directories(directories, cx) {
                                            this.error = Some(error);
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let directory_buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("paste-directory")
                    .small()
                    .ghost()
                    .label("粘贴路径…")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.paste_directory(window, cx))),
            )
            .child(
                Button::new("add-directory")
                    .primary()
                    .small()
                    .icon(Glyph::Plus)
                    .label("添加目录…")
                    .disabled(self.busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.choose_directory(None, window, cx)),
                    ),
            );

        let mut alias_rows = Vec::new();
        for (index, (name, value)) in self.aliases().into_iter().enumerate() {
            let path = value.as_str().unwrap_or_default();
            let target = self
                .collections
                .apps
                .iter()
                .find(|(_, target)| target.eq_ignore_ascii_case(path))
                .map(|(title, _)| title.as_str())
                .unwrap_or_else(|| target_name(path));
            let heading = div()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(name.clone()),
                )
                .child(div().text_color(cx.theme().muted_foreground).child("→"))
                .child(div().min_w_0().truncate().child(target.to_owned()));
            let edit = name.clone();
            alias_rows.push(
                collection_row(heading, path, ("alias-path", index), cx)
                    .child(
                        Button::new(("edit-alias", index))
                            .small()
                            .ghost()
                            .label("编辑…")
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_alias(Some(edit.clone()), window, cx);
                            })),
                    )
                    .child(
                        Button::new(("remove-alias", index))
                            .small()
                            .ghost()
                            .label("删除")
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_alias(&name, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        let mut alias_section = collection_section(
            "应用别名",
            "给应用、文件或文件夹设置一个简短的搜索词。",
            div().child(
                Button::new("add-alias")
                    .primary()
                    .small()
                    .icon(Glyph::Plus)
                    .label("添加别名…")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.edit_alias(None, window, cx))),
            ),
            alias_rows,
            "还没有应用别名",
            cx,
        );
        if let Some((name, _, _)) = &self.collections.removed_alias {
            alias_section = alias_section.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(format!("已删除「{name}」"))
                    .child(
                        Button::new("undo-alias")
                            .small()
                            .ghost()
                            .label("撤销")
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.undo_alias(window, cx)),
                            ),
                    ),
            );
        }
        vec![
            collection_section(
                "应用扫描目录",
                "扫描额外目录中的程序和快捷方式。",
                directory_buttons,
                directory_rows,
                "还没有额外的扫描目录",
                cx,
            )
            .into_any_element(),
            alias_section.into_any_element(),
        ]
    }
}

impl AliasEditor {
    fn browse(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.browsing = true;
        cx.notify();
        let dialog = rfd::AsyncFileDialog::new().set_parent(window);
        cx.spawn_in(window, async move |this, cx| {
            let choice = if folder {
                dialog.pick_folder().await
            } else {
                dialog.pick_file().await
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.browsing = false;
                if let Some(choice) = choice {
                    this.set_target(choice.path().to_string_lossy().into_owned(), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_target(&mut self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        self.target
            .update(cx, |input, cx| input.set_value(target, window, cx));
        self.show_apps = false;
        self.target_error = None;
        cx.notify();
    }
}

impl Render for AliasEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut form = div()
            .flex()
            .flex_col()
            .gap_2()
            .child("别名")
            .child(Input::new(&self.name).disabled(self.browsing))
            .when_some(self.name_error.clone(), |el, error| {
                el.child(error_text(error, cx))
            })
            .child(div().mt_2().child("目标"))
            .child(Input::new(&self.target).disabled(self.browsing))
            .when_some(self.target_error.clone(), |el, error| {
                el.child(error_text(error, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("alias-apps")
                            .small()
                            .label(if self.show_apps {
                                "收起应用列表"
                            } else {
                                "从已索引应用选择"
                            })
                            .disabled(self.browsing)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_apps = !this.show_apps;
                                if this.show_apps {
                                    this.filter.read(cx).focus_handle(cx).focus(window, cx);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("alias-file")
                            .small()
                            .ghost()
                            .label("浏览文件…")
                            .disabled(self.browsing)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.browse(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("alias-folder")
                            .small()
                            .ghost()
                            .label("浏览文件夹…")
                            .disabled(self.browsing)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.browse(true, window, cx)),
                            ),
                    ),
            );
        if self.show_apps {
            let Some(owner) = self.owner.upgrade() else {
                return form;
            };
            let owner = owner.read(cx);
            let apps = owner.collections.apps.clone();
            let loading = owner.app_names_loading;
            let query = self.filter.read(cx).value();
            let matching: Vec<_> = apps
                .iter()
                .filter(|(title, path)| model::matches_filter(&query, &[title, path]))
                .take(101)
                .collect();
            let limited = matching.len() > 100;
            let empty = matching.is_empty();
            let options = matching
                .into_iter()
                .take(100)
                .enumerate()
                .map(|(index, (title, path))| {
                    let target = path.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(title.clone())
                                .child(path_text(
                                    path,
                                    ("app-option-path", index),
                                    cx.theme().muted_foreground,
                                )),
                        )
                        .child(
                            Button::new(("choose-alias-app", index))
                                .small()
                                .label("选择")
                                .disabled(self.browsing)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_target(target.clone(), window, cx)
                                })),
                        )
                })
                .collect::<Vec<_>>();
            form = form
                .child(Input::new(&self.filter).disabled(self.browsing))
                .when(loading, |el| {
                    el.child(div().text_sm().child("正在扫描应用…"))
                })
                .when(empty && !loading, |el| {
                    el.child(div().text_sm().child("没有匹配的应用"))
                })
                .when(limited, |el| {
                    el.child(div().text_sm().child("显示前 100 项，输入名称可缩小范围"))
                })
                .child(
                    div()
                        .id("alias-app-options")
                        .max_h(px(210.))
                        .overflow_y_scrollbar()
                        .children(options),
                );
        }
        form
    }
}

fn directory_key(path: &str) -> String {
    Path::new(path)
        .components()
        .collect::<PathBuf>()
        .to_string_lossy()
        .replace('/', r"\")
        .to_lowercase()
}

fn target_name(path: &str) -> &str {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path);
    if path
        .get(..17)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"shell:AppsFolder\"))
    {
        let package = name.split('_').next().unwrap_or(name);
        package.rsplit('.').next().unwrap_or(package)
    } else {
        name
    }
}

fn error_text(message: String, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().danger).child(message)
}

fn path_text(path: &str, id: (&'static str, usize), muted: Hsla) -> impl IntoElement {
    let full = path.to_owned();
    let mut characters = path.char_indices().rev();
    let suffix = characters.nth(23).map(|(offset, _)| offset);
    let (beginning, end) = suffix.map_or((path, ""), |offset| path.split_at(offset));
    div()
        .id(id)
        .flex()
        .min_w_0()
        .text_sm()
        .text_color(muted)
        .tooltip(move |_, cx| cx.new(|_| Tooltip::new(full.clone())).into())
        .child(div().min_w_0().truncate().child(beginning.to_owned()))
        .child(div().flex_shrink_0().child(end.to_owned()))
}

fn collection_row(title: Div, path: &str, id: (&'static str, usize), cx: &App) -> Div {
    div().flex().items_center().gap_2().px_3().py_2().child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(title)
            .child(path_text(path, id, cx.theme().muted_foreground)),
    )
}

fn collection_section(
    title: &'static str,
    description: &'static str,
    actions: Div,
    rows: Vec<AnyElement>,
    empty: &'static str,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let border = theme.border;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(description),
                        ),
                )
                .child(actions.flex_shrink_0()),
        )
        .child(
            div()
                .rounded(theme.radius)
                .border_1()
                .border_color(border)
                .bg(theme.tokens.group_box)
                .when(rows.is_empty(), |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_3()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(empty),
                    )
                })
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .when(index > 0, |el| el.border_t_1().border_color(border))
                        .child(row)
                })),
        )
}
