use std::path::{Path, PathBuf};

use glide_sdk::theme::TextStyle;
use glide_sdk::widget::text;
use iced::widget::{Row as IcedRow, column, container, row};
use iced::{Alignment, Color, Element, Fill, Length, Task};

use super::common::{gated, switch_row};
use super::{Ctx, Pane};
use crate::i18n::Key as K;
use crate::icons::Icon;
use crate::services::config::{ConfigStore, Monitor, WallpaperFit};
use crate::services::display;
use crate::services::run::blocking;
use crate::services::wallpaper::{self, Gallery, Thumbnail};
use crate::theme::{self, Accent, ThemeState};
use crate::widgets::{self, Group, Row};
use glide_sdk::widget::mock as sketch;

mod tr {
    crate::i18n::catalogue! {
        Current => "Current wallpaper", "Поточні шпалери";
        Builtin => "Glide", "Glide";
        BuiltinName => "Glide default", "Типові шпалери Glide";
        BuiltinHint => "Built in, always available", "Вбудовані, завжди доступні";
        SolidName => "Solid colour", "Суцільний колір";
        FitHint => "How the picture fills screens of a different shape", "Як зображення заповнює екрани іншої форми";
        FitCoverHint => "Crops to fill", "Обрізає, щоб заповнити";
        FitContainHint => "Shows all of it", "Показує повністю";
        FitCenterHint => "Original size", "Оригінальний розмір";
        FitTileHint => "Repeats", "Повторює";
        Backdrop => "Background colour", "Колір тла";
        BackdropHint => "Fills the screen around a picture that does not cover it", "Заповнює екран навколо зображення, яке його не покриває";
        Yours => "Your pictures", "Ваші зображення";
        YoursHint => "From ~/Pictures, wallpapers and user desktop folders", "З ~/Pictures, шпалер і користувацьких тек";
        NoYours => "No pictures yet", "Поки немає зображень";
        NoYoursHint => "Put JPEG or PNG files into ~/Pictures/Wallpapers", "Покладіть файли JPEG або PNG у ~/Pictures/Wallpapers";
        OpenFolder => "Open folder", "Відкрити теку";
        System => "System wallpapers", "Системні шпалери";
        SystemHint => "Installed with your desktop environments and distribution", "Встановлені зі стільничними середовищами та дистрибутивом";
        Colours => "Solid colours", "Суцільні кольори";
        ColoursHint => "A flat colour instead of a picture", "Рівний колір замість зображення";
        CustomColour => "Custom colour", "Власний колір";
        CustomColourHint => "Hex value such as #1d2433", "Шістнадцяткове значення, як-от #1d2433";
        ColourInvalid => "Use six hex digits, like #1d2433", "Потрібно шість шістнадцяткових цифр, як-от #1d2433";
        SolidFailed => "Could not create the colour image:", "Не вдалося створити зображення кольору:";
        FolderFailed => "Could not open the folder:", "Не вдалося відкрити теку:";
        Screen => "Screen", "Екран";
        ScreenHint => "Choose a picture for all screens or for one of them", "Оберіть зображення для всіх екранів або для одного";
        AllScreens => "All", "Усі";
        SameAsOthers => "Use the shared picture", "Спільне зображення";
        Slideshow => "Slideshow", "Слайдшоу";
        SlideshowHint => "Change the picture by itself. A screen with its own picture keeps it.", "Змінювати зображення автоматично. Екран із власним зображенням зберігає його.";
        SlideshowFolder => "Folder", "Тека";
        SlideshowNoFolder => "There is no such folder", "Такої теки немає";
        SlideshowEvery => "Change every", "Змінювати кожні";
        Pixels => "px", "пкс";
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Wallpapers(Gallery),
    Progress(Gallery),
    Reload,
    Pick(PathBuf),
    UseBuiltin,
    SetFit(WallpaperFit),
    CustomPath(String),
    ApplyCustom,
    CustomChecked(Option<PathBuf>),
    CustomThumbnail(Option<Thumbnail>),
    Solid([u8; 3]),
    SolidHex(String),
    ApplySolidHex,
    SolidReady([u8; 3], Result<PathBuf, String>),
    Backdrop([u8; 3]),
    BackdropHex(String),
    OpenFolder,
    FolderOpened(Result<(), String>),
    Screens(Vec<glide_ipc::OutputInfo>),
    Screen(Option<String>),
    Shared,
    Slideshow(Slideshow),
}

#[derive(Debug, Clone)]
pub enum Slideshow {
    On(bool),
    Folder(String),
    ApplyFolder,
    Checked(Option<PathBuf>),
    Every(Minutes),
}

#[allow(clippy::struct_excessive_bools)] // independent loading and validation flags
#[derive(Debug, Default)]
pub struct Page {
    gallery: Gallery,
    loading: bool,
    loaded: bool,
    custom_path: String,
    custom_invalid: bool,
    solid_hex: String,
    solid_invalid: bool,
    backdrop_edit: Option<String>,
    error: Option<(tr::Key, String)>,
    // The colour still being written; a newer choice clears it so a late SolidReady can't override that choice.
    solid_pending: Option<[u8; 3]>,
    screens: Vec<glide_ipc::OutputInfo>,
    screen: Option<String>,
    slideshow_folder: Option<String>,
    slideshow_invalid: bool,
}

const BUILTIN: &str = "builtin";
const EVERY: [i64; 8] = [1, 5, 10, 15, 30, 60, 180, 1440];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Minutes(pub i64, String);

impl std::fmt::Display for Minutes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

impl Minutes {
    fn new(minutes: i64, c: &Ctx) -> Self {
        Self(minutes, format!("{minutes} {}", c.t(K::MinutesShort)))
    }
}

pub const PALETTE: &[[u8; 3]] = &[[0x1d, 0x24, 0x33], [0x12, 0x14, 0x18], [0x3a, 0x3d, 0x44], [0xe9, 0xe5, 0xdc]];

#[must_use]
pub fn palette() -> Vec<[u8; 3]> {
    PALETTE
        .iter()
        .copied()
        .chain(Accent::ALL.iter().map(|accent| channel_bytes(theme::to_iced_color(accent.ramp()[4]))))
        .collect()
}

fn channel_bytes(color: Color) -> [u8; 3] {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(color.r), byte(color.g), byte(color.b)]
}

fn to_color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb8(r, g, b)
}

#[must_use]
pub fn backdrop(config: &ConfigStore) -> [u8; 3] {
    config
        .get_str("general", "background")
        .and_then(|text| {
            let digits = text.trim().trim_start_matches('#');
            digits.get(..6).and_then(wallpaper::parse_hex)
        })
        .unwrap_or([0x22, 0x2c, 0x3c])
}

impl Pane for Page {
    type Msg = Msg;

    const KEYWORDS: &'static [&'static str] = &[
        "wallpaper",
        "background",
        "picture",
        "image",
        "solid",
        "colour",
        "color",
        "шпалер",
        "фон",
        "тло",
        "зображен",
        "колір",
        "slideshow",
        "слайдшоу",
    ];

    fn open(&mut self, _c: Ctx, config: &ConfigStore) -> Task<Msg> {
        let screens =
            Task::perform(blocking(|| display::read().outputs), |screens| Msg::Screens(screens.unwrap_or_default()));
        if self.loaded || self.loading {
            return screens;
        }
        Task::batch([screens, self.load(config)])
    }

    fn update(&mut self, msg: Msg, _c: Ctx, config: &mut ConfigStore) -> Task<Msg> {
        match msg {
            Msg::Wallpapers(gallery) => {
                self.gallery = gallery;
                self.loading = false;
                self.loaded = true;
            }
            Msg::Progress(gallery) if self.loading && !self.loaded => self.gallery = gallery,
            Msg::Reload => {
                if !self.loading {
                    return self.load(config);
                }
            }
            Msg::Pick(path) => {
                self.solid_pending = None;
                self.choose(config, Some(&path));
            }
            Msg::UseBuiltin => {
                self.solid_pending = None;
                self.choose(config, None);
            }
            Msg::SetFit(fit) => config.set_wallpaper_fit(fit),
            Msg::Screens(screens) => self.set_screens(screens),
            Msg::Screen(name) => {
                self.solid_pending = None;
                self.screen = name;
            }
            Msg::Shared => self.share(config),
            Msg::Slideshow(msg) => return self.update_slideshow(msg, config),
            Msg::CustomPath(path) => {
                self.custom_path = path;
                self.custom_invalid = false;
            }
            Msg::ApplyCustom => {
                let expanded = expand_home(self.custom_path.trim());
                return Task::perform(
                    blocking(move || (expanded.is_file() && wallpaper::is_image(&expanded)).then_some(expanded)),
                    |found| Msg::CustomChecked(found.flatten()),
                );
            }
            Msg::CustomChecked(found) => {
                if let Some(expanded) = found {
                    self.solid_pending = None;
                    self.choose(config, Some(&expanded));
                    self.custom_path.clear();
                    if !self.has(&expanded) {
                        return Task::perform(blocking(move || wallpaper::thumbnail(&expanded)), |thumb| {
                            Msg::CustomThumbnail(thumb.flatten())
                        });
                    }
                } else {
                    self.custom_invalid = true;
                }
            }
            Msg::CustomThumbnail(Some(thumb)) if !self.has(&thumb.path) => self.gallery.items.insert(0, thumb),
            Msg::Progress(_) | Msg::CustomThumbnail(_) => {}
            Msg::Solid(rgb) => return self.apply_solid(rgb),
            Msg::SolidHex(text) => {
                self.solid_hex = text;
                self.solid_invalid = false;
            }
            Msg::ApplySolidHex => match wallpaper::parse_hex(&self.solid_hex) {
                Some(rgb) => {
                    self.solid_hex.clear();
                    return self.apply_solid(rgb);
                }
                None => self.solid_invalid = true,
            },
            Msg::SolidReady(rgb, _) if self.solid_pending != Some(rgb) => {}
            Msg::SolidReady(rgb, Ok(path)) => {
                self.solid_pending = None;
                self.error = None;
                self.backdrop_edit = None;
                self.choose(config, Some(&path));
                config.set_str("general", "background", &wallpaper::hex(rgb));
            }
            Msg::SolidReady(_, Err(err)) => {
                self.solid_pending = None;
                self.error = Some((tr::Key::SolidFailed, err));
            }
            Msg::Backdrop(rgb) => {
                self.backdrop_edit = None;
                config.set_str("general", "background", &wallpaper::hex(rgb));
            }
            Msg::BackdropHex(value) => {
                if let Some(rgb) = wallpaper::parse_hex(&value) {
                    config.set_str("general", "background", &wallpaper::hex(rgb));
                }
                self.backdrop_edit = Some(value);
            }
            Msg::OpenFolder => {
                return Task::perform(blocking(wallpaper::open_user_folder), |result| {
                    Msg::FolderOpened(result.unwrap_or_else(|| Err(String::new())))
                });
            }
            Msg::FolderOpened(result) => {
                self.error = result.err().map(|err| (tr::Key::FolderFailed, err));
            }
        }
        Task::none()
    }

    fn view<'a>(&'a self, c: Ctx, config: &'a ConfigStore) -> Element<'a, Msg> {
        column![self.view_primary(&c, config), self.view_additional(&c, config)].spacing(theme::SECTION_GAP).into()
    }
}

impl Page {
    pub(crate) fn view_primary<'a>(&'a self, c: &Ctx, config: &'a ConfigStore) -> Element<'a, Msg> {
        let current = self.chosen(config);
        let current = current.as_deref();
        let error = self.error.as_ref().map(|(key, detail)| {
            let message = format!("{} {detail}", c.t(*key));
            widgets::banner(c.theme, crate::theme::Tone::Danger, Icon::Warning, message, None)
        });
        column![error, self.screen_group(c, config), self.gallery_group(c, current), self.fit_group(c, config)]
            .spacing(theme::SECTION_GAP)
            .into()
    }

    pub(crate) fn view_additional<'a>(&'a self, c: &Ctx, config: &'a ConfigStore) -> Element<'a, Msg> {
        let current = self.chosen(config);
        let current = current.as_deref();
        column![
            self.hero(c, config, current),
            self.slideshow_group(c, config),
            self.colours_group(c, current),
            self.custom_group(c)
        ]
        .spacing(theme::SECTION_GAP)
        .into()
    }
}

enum Look<'a> {
    Picture(&'a Thumbnail),
    Solid([u8; 3]),
    Pending,
}

impl Page {
    fn set_screens(&mut self, screens: Vec<glide_ipc::OutputInfo>) {
        if self.screen.as_ref().is_some_and(|name| !screens.iter().any(|screen| screen.name == *name)) {
            self.screen = None;
        }
        self.screens = screens;
    }

    fn share(&mut self, config: &mut ConfigStore) {
        self.solid_pending = None;
        if let Some(monitor) = self.monitor() {
            config.set_output_wallpaper(monitor, None);
        }
    }

    fn monitor(&self) -> Option<Monitor> {
        let name = self.screen.as_deref()?;
        let screen = self.screens.iter().find(|screen| screen.name == name);
        Some(screen.map_or_else(|| Monitor::from(name), Monitor::from))
    }

    fn update_slideshow(&mut self, msg: Slideshow, config: &mut ConfigStore) -> Task<Msg> {
        match msg {
            Slideshow::On(false) => config.remove("general", "wallpaper-folder"),
            Slideshow::On(true) => {
                return Task::perform(
                    blocking(|| wallpaper::user_folder().filter(|folder| folder.is_dir())),
                    |found| {
                        Msg::Slideshow(Slideshow::Checked(
                            found.flatten().or_else(|| Some(PathBuf::from("/usr/share/backgrounds"))),
                        ))
                    },
                );
            }
            Slideshow::Folder(text) => {
                self.slideshow_folder = Some(text);
                self.slideshow_invalid = false;
            }
            Slideshow::ApplyFolder => {
                let Some(folder) = self.slideshow_folder.as_deref().map(|text| expand_home(text.trim())) else {
                    return Task::none();
                };
                return Task::perform(blocking(move || folder.is_dir().then_some(folder)), |found| {
                    Msg::Slideshow(Slideshow::Checked(found.flatten()))
                });
            }
            Slideshow::Checked(Some(folder)) => {
                self.slideshow_folder = None;
                self.slideshow_invalid = false;
                config.set_str("general", "wallpaper-folder", &folder.to_string_lossy());
            }
            Slideshow::Checked(None) => self.slideshow_invalid = true,
            Slideshow::Every(minutes) => config.set_int("general", "wallpaper-interval-minutes", minutes.0),
        }
        Task::none()
    }

    fn chosen(&self, config: &ConfigStore) -> Option<PathBuf> {
        let own = self.monitor().and_then(|monitor| config.output_wallpaper(monitor));
        own.or_else(|| config.wallpaper()).filter(|path| path != Path::new(BUILTIN))
    }

    fn choose(&self, config: &mut ConfigStore, path: Option<&Path>) {
        if let Some(monitor) = self.monitor() {
            config.set_output_wallpaper(monitor.clone(), Some(path.unwrap_or(Path::new(BUILTIN))));
            config.tag_output(monitor);
            return;
        }
        for screen in &self.screens {
            config.set_output_wallpaper(screen, None);
        }
        config.remove("general", "wallpaper-folder");
        config.set_wallpaper(path);
    }

    fn screen_group<'a>(&'a self, c: &Ctx, config: &'a ConfigStore) -> Option<Element<'a, Msg>> {
        if self.screens.len() < 2 {
            return None;
        }
        let t = c.theme;
        let mut options = vec![(0, c.t(tr::Key::AllScreens).to_string())];
        options.extend(self.screens.iter().enumerate().map(|(index, screen)| (index + 1, screen.name.clone())));
        let selected = self.screens.iter().position(|screen| Some(&screen.name) == self.screen.as_ref());
        let pick = |index: usize| {
            Msg::Screen(
                index.checked_sub(1).and_then(|index| self.screens.get(index)).map(|screen| screen.name.clone()),
            )
        };
        let own = self.monitor().is_some_and(|monitor| config.output_wallpaper(monitor).is_some());
        let row = Row::new(t, c.t(tr::Key::Screen))
            .subtitle(c.t(tr::Key::ScreenHint))
            .suffix(gated(*c, widgets::segmented(t, options, selected.map_or(0, |index| index + 1), pick)))
            .stacked(t.compact)
            .build();
        let mut group = Group::new(t).push(row);
        if own {
            let shared = widgets::secondary(t, c.t(tr::Key::SameAsOthers), Some(Msg::Shared));
            group = group.push(container(gated(*c, shared)).padding([8.0, theme::ROW_PADDING_X]));
        }
        Some(group.build())
    }

    fn slideshow_group<'a>(&'a self, c: &Ctx, config: &'a ConfigStore) -> Element<'a, Msg> {
        let t = c.theme;
        let folder = config.wallpaper_folder();
        let title = c.t(tr::Key::Slideshow);
        let mut group =
            Group::new(t).push(switch_row(*c, title, c.t(tr::Key::SlideshowHint), folder.is_some(), |on| {
                Msg::Slideshow(Slideshow::On(on))
            }));
        if let Some(folder) = folder {
            let folder = folder.to_string_lossy();
            let typed = self.slideshow_folder.as_deref().unwrap_or(&folder);
            let field = widgets::field(
                t,
                "~/Pictures/Wallpapers",
                typed,
                |text| Msg::Slideshow(Slideshow::Folder(text)),
                Some(Msg::Slideshow(Slideshow::ApplyFolder)),
                self.slideshow_invalid,
            );
            let mut row = Row::new(t, c.t(tr::Key::SlideshowFolder));
            if self.slideshow_invalid {
                row = row.subtitle(c.t(tr::Key::SlideshowNoFolder));
            }
            let every = config.int_or("general", "wallpaper-interval-minutes", 30);
            let choices = EVERY.iter().map(|&minutes| Minutes::new(minutes, c)).collect();
            let every = widgets::dropdown(
                t,
                choices,
                Some(Minutes::new(every, c)),
                |every| Msg::Slideshow(Slideshow::Every(every)),
                140.0,
            );
            group = group
                .push(row.suffix(apply_field(c, field, Msg::Slideshow(Slideshow::ApplyFolder), 340.0)).build())
                .push(Row::new(t, c.t(tr::Key::SlideshowEvery)).suffix(gated(*c, every)).build());
        }
        group.build()
    }

    fn load(&mut self, config: &ConfigStore) -> Task<Msg> {
        self.loading = true;
        let current = config.wallpaper();
        let (progress, partial) = iced::futures::channel::mpsc::unbounded();
        let work = move || {
            wallpaper::gallery(current.as_deref(), |gallery| {
                let _ = progress.unbounded_send(gallery);
            })
        };
        Task::batch([
            Task::run(partial, Msg::Progress),
            Task::perform(blocking(work), |gallery| Msg::Wallpapers(gallery.unwrap_or_default())),
        ])
    }

    fn apply_solid(&mut self, rgb: [u8; 3]) -> Task<Msg> {
        self.solid_pending = Some(rgb);
        Task::perform(blocking(move || wallpaper::write_solid(rgb)), move |path| {
            Msg::SolidReady(rgb, path.unwrap_or_else(|| Err(String::from("cancelled"))))
        })
    }

    fn has(&self, path: &Path) -> bool {
        self.gallery.items.iter().any(|thumb| thumb.path == path)
    }

    fn look<'a>(&'a self, current: Option<&Path>) -> Look<'a> {
        match current {
            None => self.gallery.builtin.as_ref().map_or(Look::Pending, Look::Picture),
            Some(path) => {
                if let Some(rgb) = wallpaper::solid_color(path) {
                    return Look::Solid(rgb);
                }
                self.gallery.items.iter().find(|thumb| thumb.path == path).map_or(Look::Pending, Look::Picture)
            }
        }
    }

    fn hero<'a>(&'a self, c: &Ctx, config: &'a ConfigStore, current: Option<&Path>) -> Element<'a, Msg> {
        let t = c.theme;
        let fit = config.wallpaper_fit();
        let look = self.look(current);
        let (name, detail) = match (&look, current) {
            (Look::Solid(rgb), _) => (c.t(tr::Key::SolidName).to_string(), wallpaper::hex(*rgb).to_uppercase()),
            (_, None) => (c.t(tr::Key::BuiltinName).to_string(), c.t(tr::Key::BuiltinHint).to_string()),
            (look, Some(path)) => (
                path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                match look {
                    Look::Picture(thumb) => format!(
                        "{} × {} {} · {}",
                        thumb.width,
                        thumb.height,
                        c.t(tr::Key::Pixels),
                        path.parent().map_or_else(String::new, |dir| dir.to_string_lossy().into_owned())
                    ),
                    _ => path.to_string_lossy().into_owned(),
                },
            ),
        };
        let screen = render(&t, &look, fit, backdrop(config), HERO_W, HERO_H);
        let framed = sketch::desktop_over(t, screen, HERO_W, HERO_H);
        let status: Element<'a, Msg> = if self.loading {
            widgets::spinner_label(t, c.t(K::Loading))
        } else {
            widgets::icon_button(t, Icon::Refresh, Some(Msg::Reload))
        };
        Group::new(t)
            .title(c.t(tr::Key::Current))
            .suffix(status)
            .push(container(framed).center_x(Fill).padding([16, 12]))
            .push(Row::new(t, name).subtitle(detail).prefix(widgets::tile(Icon::Image, t.acc_bg(), 32.0)).build())
            .build()
    }

    fn fit_group<'a>(&'a self, c: &Ctx, config: &'a ConfigStore) -> Element<'a, Msg> {
        let t = c.theme;
        let fit = config.wallpaper_fit();
        let colour = backdrop(config);
        let choices = |options: &[WallpaperFit]| {
            let options = options.iter().map(|&option| (option, c.t(fit_keys(option).0).to_string())).collect();
            gated(*c, widgets::segmented(t, options, fit, Msg::SetFit))
        };
        let label = Row::new(t, c.t(K::WallpaperFit)).subtitle(c.t(tr::Key::FitHint));
        let mut group = if t.compact {
            Group::new(t)
                .push(label.build())
                .push(container(choices(&WallpaperFit::ALL[..2])).padding([4.0, theme::ROW_PADDING_X]))
                .push(container(choices(&WallpaperFit::ALL[2..])).padding([4.0, theme::ROW_PADDING_X]))
        } else {
            Group::new(t).push(label.suffix(choices(WallpaperFit::ALL)).build())
        };
        let formatted = wallpaper::hex(colour);
        let value = self
            .backdrop_edit
            .as_deref()
            .filter(|value| wallpaper::parse_hex(value).is_none_or(|rgb| rgb == colour))
            .unwrap_or(&formatted);
        let field = widgets::field(t, "#222c3c", value, Msg::BackdropHex, None, wallpaper::parse_hex(value).is_none())
            .width(110);
        let swatch = container(iced::widget::space::Space::new().width(24).height(24)).style(move |_| {
            iced::widget::container::Style {
                background: Some(to_color(colour).into()),
                border: iced::Border { radius: theme::R1.into(), ..Default::default() },
                ..Default::default()
            }
        });
        let controls = container(gated(*c, row![swatch, field].spacing(10).align_y(Alignment::Center))).width(144);
        group = group
            .push(Row::new(t, c.t(tr::Key::Backdrop)).subtitle(c.t(tr::Key::BackdropHint)).suffix(controls).build());
        if matches!(fit, WallpaperFit::Contain | WallpaperFit::Center) {
            let swatches = swatches(&t, 2.0, 18.0, |rgb| rgb == colour, Msg::Backdrop);
            group = group.push(container(gated(*c, swatches)).padding([4.0, theme::ROW_PADDING_X]));
        }
        group.build()
    }

    fn gallery_group<'a>(&'a self, c: &Ctx, current: Option<&Path>) -> Element<'a, Msg> {
        let t = c.theme;
        let pick = |thumb: &Thumbnail, background| {
            tile(
                &t,
                current == Some(thumb.path.as_path()),
                Msg::Pick(thumb.path.clone()),
                picture(thumb, None, &t, background),
            )
        };
        let builtin = self.gallery.builtin.as_ref().map(|builtin| {
            tile(&t, current.is_none(), Msg::UseBuiltin, picture(builtin, Some(c.t(tr::Key::Builtin)), &t, t.win_bg()))
        });
        let empty = (self.loaded && self.gallery.items.is_empty() && self.gallery.builtin.is_none())
            .then(|| widgets::list_empty(t, Icon::Image, c.t(tr::Key::NoYours), c.t(tr::Key::NoYoursHint)));
        let pictures =
            builtin.into_iter().chain(self.gallery.items.iter().map(|thumb| pick(thumb, t.win_bg()))).collect();
        let heading = row![
            text(c.t(K::Wallpaper), TextStyle::HEAD).color(t.fg_1()),
            iced::widget::space::horizontal(),
            widgets::link(t, c.t(tr::Key::OpenFolder), Some(Msg::OpenFolder)),
        ]
        .align_y(Alignment::Center);
        column![heading, gated(*c, grid(pictures, t.compact)), empty].spacing(8).into()
    }

    fn colours_group<'a>(&'a self, c: &Ctx, current: Option<&Path>) -> Element<'a, Msg> {
        let t = c.theme;
        let selected = current.and_then(wallpaper::solid_color);
        let swatches = swatches(&t, 4.0, 28.0, |rgb| selected == Some(rgb), Msg::Solid);
        let field =
            widgets::field(t, "#1d2433", &self.solid_hex, Msg::SolidHex, Some(Msg::ApplySolidHex), self.solid_invalid);
        Group::new(t)
            .title(c.t(tr::Key::Colours))
            .description(c.t(tr::Key::ColoursHint))
            .push(container(gated(*c, swatches)).padding([10.0, theme::ROW_PADDING_X]))
            .push(
                Row::new(t, c.t(tr::Key::CustomColour))
                    .subtitle(if self.solid_invalid {
                        c.t(tr::Key::ColourInvalid)
                    } else {
                        c.t(tr::Key::CustomColourHint)
                    })
                    .suffix(apply_field(c, field, Msg::ApplySolidHex, 240.0))
                    .build(),
            )
            .build()
    }

    fn custom_group<'a>(&'a self, c: &Ctx) -> Element<'a, Msg> {
        let t = c.theme;
        let custom = widgets::field(
            t,
            c.t(K::WallpaperPathPlaceholder),
            &self.custom_path,
            Msg::CustomPath,
            Some(Msg::ApplyCustom),
            self.custom_invalid,
        );
        Group::new(t)
            .push(
                Row::new(t, c.t(K::CustomImage))
                    .subtitle(if self.custom_invalid { c.t(K::ImageNotFound) } else { c.t(K::CustomImageHint) })
                    .suffix(apply_field(c, custom, Msg::ApplyCustom, 340.0))
                    .build(),
            )
            .build()
    }
}

fn apply_field<'a>(c: &Ctx, field: iced::widget::TextInput<'a, Msg>, apply: Msg, width: f32) -> Element<'a, Msg> {
    let t = c.theme;
    let line = row![field.width(Fill), widgets::secondary(t, c.t(K::Apply), Some(apply))]
        .spacing(8)
        .align_y(Alignment::Center);
    gated(*c, widgets::flexible(line, width))
}

fn swatches<'a>(
    t: &ThemeState, spacing: f32, size: f32, selected: impl Fn([u8; 3]) -> bool, on_press: fn([u8; 3]) -> Msg,
) -> iced::widget::row::Wrapping<'a, Msg> {
    IcedRow::with_children(
        palette()
            .into_iter()
            .map(|rgb| widgets::colour_swatch(*t, to_color(rgb), selected(rgb), Some(on_press(rgb)), size)),
    )
    .spacing(spacing)
    .align_y(Alignment::Center)
    .wrap()
}

pub(crate) const HERO_W: f32 = 400.0;
pub(crate) const HERO_H: f32 = 225.0;
pub(crate) const REFERENCE_WIDTH: f32 = 1920.0;

const fn fit_keys(fit: WallpaperFit) -> (K, tr::Key) {
    match fit {
        WallpaperFit::Cover => (K::FitCover, tr::Key::FitCoverHint),
        WallpaperFit::Contain => (K::FitContain, tr::Key::FitContainHint),
        WallpaperFit::Center => (K::FitCenter, tr::Key::FitCenterHint),
        WallpaperFit::Tile => (K::FitTile, tr::Key::FitTileHint),
    }
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

fn render<'a>(
    t: &ThemeState, look: &Look<'_>, fit: WallpaperFit, backdrop: [u8; 3], width: f32, height: f32,
) -> Element<'a, Msg> {
    let wallpaper = match look {
        Look::Solid(rgb) => sketch::Wallpaper::Solid(to_color(*rgb)),
        Look::Pending => sketch::Wallpaper::Pending,
        Look::Picture(thumb) => sketch::Wallpaper::Picture {
            handle: thumb.handle.clone(),
            width: thumb.width as f32,
            height: thumb.height as f32,
        },
    };
    let fit = match fit {
        WallpaperFit::Cover => sketch::Fit::Cover,
        WallpaperFit::Contain => sketch::Fit::Contain,
        WallpaperFit::Center => sketch::Fit::Center,
        WallpaperFit::Tile => sketch::Fit::Tile,
    };
    sketch::wallpaper(*t, &wallpaper, fit, to_color(backdrop), width, height, REFERENCE_WIDTH)
}

fn picture<'a>(thumb: &Thumbnail, badge: Option<&'a str>, t: &ThemeState, background: Color) -> Element<'a, Msg> {
    glide_sdk::anim::collapse(
        true,
        container(iced::widget::stack![
            glide_sdk::widget::captioned_picture(&widgets::paint(t), thumb.handle.clone(), TILE_H, theme::R2, badge),
            iced::widget::canvas::Canvas::new(Corners(background)).width(Fill).height(TILE_H),
        ])
        .width(Fill)
        .height(TILE_H),
    )
}

struct Corners(Color);

impl iced::widget::canvas::Program<Msg> for Corners {
    type State = ();

    fn draw(
        &self, (): &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: iced::Rectangle, _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{Frame, Path};
        let mut frame = Frame::new(renderer, bounds.size());
        let radius = theme::R2.min(bounds.width / 2.0).min(bounds.height / 2.0);
        for (x, y, sx, sy) in [
            (0.0, 0.0, 1.0, 1.0),
            (bounds.width, 0.0, -1.0, 1.0),
            (0.0, bounds.height, 1.0, -1.0),
            (bounds.width, bounds.height, -1.0, -1.0),
        ] {
            let point = |dx: f32, dy: f32| iced::Point::new(x + sx * dx, y + sy * dy);
            let path = Path::new(|p| {
                p.move_to(point(radius, 0.0));
                p.line_to(point(0.0, 0.0));
                p.line_to(point(0.0, radius));
                p.bezier_curve_to(point(0.0, radius * 0.447_715), point(radius * 0.447_715, 0.0), point(radius, 0.0));
                p.close();
            });
            frame.fill(&path, self.0);
        }
        vec![frame.into_geometry()]
    }
}

pub const TILE_H: f32 = 84.0;

fn tile<'a>(t: &ThemeState, selected: bool, message: Msg, content: Element<'a, Msg>) -> Element<'a, Msg> {
    container(glide_sdk::widget::frame_button(&widgets::paint(t), content, selected, message))
        .width(Length::FillPortion(1))
        .into()
}

fn grid(tiles: Vec<Element<'_, Msg>>, compact: bool) -> Element<'_, Msg> {
    widgets::grid(tiles, if compact { 3 } else { 6 }, 8.0)
}
