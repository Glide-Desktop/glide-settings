use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glide_ipc::config::{SHELL, Values};
use serde_json::Value;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use crate::i18n::Lang;
use crate::theme::{Accent, Appearance};

#[derive(Clone)]
pub enum Backend {
    Service(Arc<glide_app::config::Client>),
    Memory(Arc<Mutex<Values>>),
}

impl std::fmt::Debug for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Service(_) => "Backend::Service",
            Self::Memory(_) => "Backend::Memory",
        })
    }
}

impl Backend {
    #[must_use]
    pub fn memory(values: Values) -> Self {
        Self::Memory(Arc::new(Mutex::new(values)))
    }

    #[must_use]
    pub fn memory_from_toml(text: &str) -> Self {
        Self::memory(text.parse::<DocumentMut>().map(|doc| values_of(&doc)).unwrap_or_default())
    }

    fn read(&self) -> Result<Values, String> {
        match self {
            Self::Service(client) => client.get_all(SHELL).map_err(|err| err.to_string()),
            Self::Memory(values) => Ok(values.lock().map_err(|err| err.to_string())?.clone()),
        }
    }

    fn write(&self, set: &Values, reset: &[String]) -> Result<(), String> {
        match self {
            Self::Service(client) => {
                if !set.is_empty() {
                    client.set_many(SHELL, set).map_err(|err| err.to_string())?;
                }
                if !reset.is_empty() {
                    client.reset(SHELL, reset).map_err(|err| err.to_string())?;
                }
                Ok(())
            }
            Self::Memory(values) => {
                let mut values = values.lock().map_err(|err| err.to_string())?;
                values.extend(set.iter().map(|(key, value)| (key.clone(), value.clone())));
                values.retain(|key, _| !reset.contains(key));
                Ok(())
            }
        }
    }
}

fn without_nulls(value: Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Object(map) => {
            Some(Value::Object(map.into_iter().filter_map(|(key, value)| Some((key, without_nulls(value)?))).collect()))
        }
        Value::Array(items) => Some(Value::Array(items.into_iter().filter_map(without_nulls).collect())),
        value => Some(value),
    }
}

fn doc_from(values: &Values) -> Result<DocumentMut, String> {
    let nested = without_nulls(glide_ipc::config::nest(values)).unwrap_or_default();
    let table = toml::Value::try_from(nested).map_err(|err| err.to_string())?;
    let text = toml::to_string(&table).map_err(|err| err.to_string())?;
    text.parse::<DocumentMut>().map_err(|err| err.to_string())
}

fn values_of(doc: &DocumentMut) -> Values {
    let table = doc.to_string().parse::<toml::Table>().unwrap_or_default();
    serde_json::to_value(table).map(glide_ipc::config::flatten).unwrap_or_default()
}

fn qualified((table, key): (&str, &str)) -> String {
    format!("{table}.{key}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WallpaperFit {
    #[default]
    Cover,
    Contain,
    Center,
    Tile,
}

impl WallpaperFit {
    pub const ALL: &'static [Self] = &[Self::Cover, Self::Contain, Self::Center, Self::Tile];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Center => "center",
            Self::Tile => "tile",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|fit| fit.key() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccelProfile {
    #[default]
    Adaptive,
    Flat,
}

impl AccelProfile {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::Flat => "flat",
        }
    }
}

#[must_use]
pub(crate) const fn appearance_key(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::Light => "light",
        Appearance::Dark => "dark",
    }
}

#[must_use]
pub const fn accent_key(accent: Accent) -> &'static str {
    match accent {
        Accent::Azurit => "blue",
        Accent::Malachite => "teal",
        Accent::Conifer => "green",
        Accent::Amber => "amber",
        Accent::Terracotta => "orange",
        Accent::Cinnabar => "red",
        Accent::Amethyst => "purple",
        Accent::Graphite => "graphite",
    }
}

#[must_use]
pub fn parse_clock(text: &str) -> Option<u16> {
    let (hours, minutes) = text.trim().split_once(':')?;
    if minutes.len() != 2 {
        return None;
    }
    let hours: u16 = hours.parse().ok()?;
    let minutes: u16 = minutes.parse().ok()?;
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

#[must_use]
pub fn parse_error_summary(text: &str, message: &str, offset: Option<usize>) -> String {
    let message = message.trim();
    let Some(offset) = offset.filter(|offset| text.is_char_boundary(*offset)) else {
        return message.to_string();
    };
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    format!("line {line}, column {column}: {message}")
}

fn float(item: &Item) -> Option<f64> {
    item.as_float().or_else(|| item.as_integer().map(|v| v as f64))
}

fn bare(value: &toml_edit::Value) -> String {
    value.clone().decorated("", "").to_string()
}

#[must_use]
pub fn round_to(value: f64, step: f64) -> f64 {
    (value / step).round() * step
}

fn system_keyboard() -> &'static glide_config::SystemKeyboard {
    static KEYBOARD: std::sync::OnceLock<glide_config::SystemKeyboard> = std::sync::OnceLock::new();
    KEYBOARD.get_or_init(glide_config::SystemKeyboard::detect)
}
pub(crate) const DEFAULT_REPEAT_DELAY: i64 = 200;
pub(crate) const DEFAULT_REPEAT_RATE: i64 = 25;
pub const DEFAULT_ITEM_SIZE: i64 = 56;
pub const DEFAULT_ICON_SIZE: i64 = 44;
pub(crate) const DEFAULT_TITLEBAR_HEIGHT: i64 = glide_sdk::theme::component::WINDOW_HEADER as i64;
pub(crate) const DEFAULT_BORDER_WIDTH: i64 = 1;
pub(crate) const DEFAULT_BLANK_AFTER: i64 = 600;
pub(crate) const DEFAULT_BATTERY_LOW: i64 = 20;
pub(crate) const DEFAULT_MAX_VOLUME: i64 = 100;
pub(crate) const DEFAULT_NIGHT_LIGHT_KELVIN: i64 = 4000;

pub const SPEED_MIN: f64 = 0.5;
pub const SPEED_MAX: f64 = 2.0;

#[must_use]
pub fn icon_size_for(item_size: i64) -> i64 {
    let exact = item_size * DEFAULT_ICON_SIZE;
    let nearest = (exact + DEFAULT_ITEM_SIZE / 2) / DEFAULT_ITEM_SIZE;
    if (item_size - nearest) % 2 == 0 {
        return nearest;
    }
    let below = nearest - 1;
    let above = nearest + 1;
    if (above * DEFAULT_ITEM_SIZE - exact).abs() < (below * DEFAULT_ITEM_SIZE - exact).abs() { above } else { below }
}

#[must_use]
pub fn speed_from_multiplier(multiplier: f64) -> f64 {
    if !multiplier.is_finite() || multiplier <= 0.0 {
        return SPEED_MAX;
    }
    round_to((1.0 / multiplier).clamp(SPEED_MIN, SPEED_MAX), 0.05)
}

#[must_use]
pub fn multiplier_from_speed(speed: f64) -> f64 {
    let speed = if speed.is_finite() { speed } else { 1.0 };
    round_to(1.0 / speed.clamp(SPEED_MIN, SPEED_MAX), 0.01)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    name: String,
    make: String,
    model: String,
}

impl From<String> for Monitor {
    fn from(name: String) -> Self {
        Self { name, make: String::new(), model: String::new() }
    }
}

impl From<&str> for Monitor {
    fn from(name: &str) -> Self {
        Self::from(name.to_string())
    }
}

impl From<&glide_ipc::OutputInfo> for Monitor {
    fn from(output: &glide_ipc::OutputInfo) -> Self {
        Self { name: output.name.clone(), make: output.make.clone(), model: output.model.clone() }
    }
}

impl Monitor {
    fn score(&self, table: &Table) -> Option<u8> {
        let given = |key: &str| table.get(key).and_then(Item::as_str).map(str::trim).filter(|text| !text.is_empty());
        let named = given("name") == Some(self.name.as_str());
        let (make, model) = (given("make"), given("model"));
        if (make.is_none() && model.is_none() && given("serial").is_none())
            || (self.make.is_empty() && self.model.is_empty())
        {
            return named.then_some(1);
        }
        let same =
            make.is_none_or(|make| make == self.make.trim()) && model.is_none_or(|model| model == self.model.trim());
        same.then_some(if named { 3 } else { 2 })
    }

    fn owns(&self, table: &Table) -> bool {
        table.get("name").and_then(Item::as_str) == Some(self.name.as_str())
    }

    fn own_in(&self, tables: &ArrayOfTables) -> Option<usize> {
        self.find_in(tables).filter(|index| tables.get(*index).is_some_and(|table| self.owns(table)))
    }

    fn find_in(&self, tables: &ArrayOfTables) -> Option<usize> {
        let scores = tables.iter().enumerate().filter_map(|(index, table)| Some((self.score(table)?, index)));
        scores.max_by_key(|(score, index)| (*score, std::cmp::Reverse(*index))).map(|(_, index)| index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFault {
    Io,
    Parse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HistoryValue {
    Value(Option<String>),
    Unsupported,
}

#[derive(Debug, Clone)]
pub(crate) struct Save {
    backend: Backend,
    base: Values,
    values: Values,
    history_values: [HistoryValue; 2],
}

#[derive(Debug, Clone)]
pub struct Saved {
    result: Result<(), String>,
    fresh: Option<DocumentMut>,
    values: Values,
    history_values: [HistoryValue; 2],
}

impl Save {
    fn write(&self) -> Result<(), String> {
        let set: Values = self
            .values
            .iter()
            .filter(|(key, value)| self.base.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let reset: Vec<String> = self.base.keys().filter(|key| !self.values.contains_key(*key)).cloned().collect();
        if set.is_empty() && reset.is_empty() {
            return Ok(());
        }
        let fresh = values_of(&ConfigStore::fresh(&self.backend)?);
        if set.keys().chain(&reset).any(|key| fresh.get(key) != self.base.get(key)) {
            return Err("settings changed since they were read".to_string());
        }
        self.backend.write(&set, &reset)
    }

    pub(crate) fn run(self) -> Saved {
        let result = self.write();
        let fresh = if result.is_err() { ConfigStore::fresh(&self.backend).ok() } else { None };
        Saved { result, fresh, values: self.values, history_values: self.history_values }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    backend: Option<Backend>,
    doc: DocumentMut,
    saved: Values,
    saved_history_values: [HistoryValue; 2],
    history: super::history::History,
    error: Option<(ConfigFault, String)>,
    dirty: bool,
    saving: bool,
    system_language: Lang,
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self {
            backend: None,
            doc: DocumentMut::new(),
            saved: Values::new(),
            saved_history_values: [HistoryValue::Value(None), HistoryValue::Value(None)],
            history: super::history::History::default(),
            error: None,
            dirty: false,
            saving: false,
            system_language: Lang::from_env(),
        }
    }
}

impl ConfigStore {
    #[must_use]
    pub fn load() -> Self {
        match glide_app::config::Client::session() {
            Ok(client) => Self::with_backend(Backend::Service(Arc::new(client))),
            Err(err) => Self { error: Some((ConfigFault::Io, err.to_string())), ..Self::default() },
        }
    }

    #[must_use]
    pub fn with_backend(backend: Backend) -> Self {
        let loaded = backend.read().and_then(|values| doc_from(&values));
        let mut store = match loaded {
            Ok(doc) => Self::with_doc(doc),
            Err(err) => Self { error: Some((ConfigFault::Io, err)), ..Self::default() },
        };
        store.backend = Some(backend);
        store
    }

    fn with_doc(doc: DocumentMut) -> Self {
        let mut store = Self { saved: values_of(&doc), doc, ..Self::default() };
        store.saved_history_values = store.history_values();
        store
    }

    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.parse::<DocumentMut>() {
            Ok(doc) => Self::with_doc(doc),
            Err(err) => Self {
                error: Some((
                    ConfigFault::Parse,
                    parse_error_summary(text, err.message(), err.span().map(|span| span.start)),
                )),
                ..Self::default()
            },
        }
    }

    fn fresh(backend: &Backend) -> Result<DocumentMut, String> {
        backend.read().and_then(|values| doc_from(&values))
    }

    fn reload(&mut self, doc: DocumentMut) {
        let (backend, history, system_language) =
            (self.backend.take(), std::mem::take(&mut self.history), self.system_language);
        *self = Self::with_doc(doc).with_system_language(system_language);
        self.backend = backend;
        self.history = history;
    }

    pub fn refresh_if_changed(&mut self) -> bool {
        if self.dirty {
            return false;
        }
        self.fetch().is_some_and(|fetch| self.apply_fresh(fetch()))
    }

    /// The backend read behind a refresh, so the app can run it off the UI thread.
    #[must_use]
    pub fn fetch(&self) -> Option<impl FnOnce() -> Result<DocumentMut, String> + Send + 'static + use<>> {
        let backend = self.backend.clone()?;
        Some(move || Self::fresh(&backend))
    }

    pub fn apply_fresh(&mut self, fresh: Result<DocumentMut, String>) -> bool {
        let Ok(doc) = fresh else {
            return false;
        };
        if self.dirty || self.saving || (self.error.is_none() && values_of(&doc) == self.saved) {
            return false;
        }
        self.reload(doc);
        true
    }

    #[must_use]
    pub const fn connected(&self) -> bool {
        self.backend.is_some()
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_ref().map(|(_, message)| message.as_str())
    }

    #[must_use]
    pub fn fault(&self) -> Option<ConfigFault> {
        self.error.as_ref().map(|(fault, _)| *fault)
    }

    #[must_use]
    pub const fn writable(&self) -> bool {
        self.error.is_none()
    }

    #[must_use]
    pub(crate) const fn is_saving(&self) -> bool {
        self.saving
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn save_dirty(&mut self) -> Result<bool, String> {
        if !self.dirty {
            return Ok(false);
        }
        self.save()?;
        self.dirty = false;
        Ok(true)
    }

    pub(crate) fn begin_save(&mut self) -> Result<Option<Save>, String> {
        if !self.dirty || self.saving {
            return Ok(None);
        }
        let save = self.pending_save()?;
        self.dirty = false;
        self.saving = save.is_some();
        Ok(save)
    }

    pub(crate) fn finish_save(&mut self, outcome: Option<Saved>) -> Result<(), String> {
        self.saving = false;
        let Some(outcome) = outcome else {
            self.dirty = true;
            return Err("cancelled".to_string());
        };
        match outcome.result {
            Ok(()) => {
                self.accept(outcome.values, outcome.history_values);
                Ok(())
            }
            Err(err) => {
                self.dirty = true;
                if let Some(doc) = outcome.fresh {
                    self.reload(doc);
                }
                Err(err)
            }
        }
    }

    #[must_use]
    pub fn to_text(&self) -> String {
        self.doc.to_string()
    }

    fn pending_save(&self) -> Result<Option<Save>, String> {
        if let Some(message) = self.error() {
            return Err(message.to_string());
        }
        Ok(self.backend.clone().map(|backend| Save {
            backend,
            base: self.saved.clone(),
            values: values_of(&self.doc),
            history_values: self.history_values(),
        }))
    }

    pub fn save(&mut self) -> Result<(), String> {
        if let Some(save) = self.pending_save()? {
            save.write()?;
            self.accept(save.values, save.history_values);
        }
        Ok(())
    }

    fn accept(&mut self, saved: Values, values: [HistoryValue; 2]) {
        self.saved = saved;
        for (index, setting) in
            [super::history::Setting::Accent, super::history::Setting::DockAutohide].into_iter().enumerate()
        {
            if let (HistoryValue::Value(before), HistoryValue::Value(after)) =
                (&self.saved_history_values[index], &values[index])
            {
                self.history.record_saved(setting, before.clone(), after.clone());
            } else if self.saved_history_values[index] != values[index] {
                self.history.discard_setting(setting);
            }
        }
        self.saved_history_values = values;
    }

    fn history_values(&self) -> [HistoryValue; 2] {
        [super::history::Setting::Accent, super::history::Setting::DockAutohide].map(|setting| {
            let (table, key) = setting.key();
            let Some(table) = self.doc.get(table) else { return HistoryValue::Value(None) };
            let Some(table) = table.as_table_like() else { return HistoryValue::Unsupported };
            match table.get(key) {
                Some(value) => value
                    .as_str()
                    .map_or(HistoryValue::Unsupported, |value| HistoryValue::Value(Some(value.to_owned()))),
                None => HistoryValue::Value(None),
            }
        })
    }

    #[must_use]
    pub const fn history(&self) -> &super::history::History {
        &self.history
    }

    pub fn undo_history(&mut self, change: &super::history::Change) -> Result<bool, String> {
        use super::history::Undo;

        if self.dirty || self.saving {
            return Err("unsaved settings".to_string());
        }
        if let Some(error) = self.error() {
            return Err(error.to_string());
        }
        let Some(index) = self.history.entries().iter().position(|entry| entry == change) else {
            return Ok(false);
        };
        if !matches!(self.history.prepare_undo(index, change.after.as_deref()), Undo::Ready(_)) {
            return Ok(false);
        }
        let backend = self.backend.clone().ok_or_else(|| "the settings service is not connected".to_string())?;
        let key = qualified(change.setting.key());
        let fresh = values_of(&Self::fresh(&backend)?);
        let current = fresh.get(&key);
        if current.is_some_and(|value| !value.is_string()) || current.and_then(Value::as_str) != change.after.as_deref()
        {
            return Err("settings value changed".to_string());
        }
        match &change.before {
            Some(before) => backend.write(&Values::from([(key, Value::from(before.as_str()))]), &[])?,
            None => backend.write(&Values::new(), &[key])?,
        }
        self.reload(Self::fresh(&backend)?);
        assert!(self.history.acknowledge_undo(change));
        Ok(true)
    }

    pub fn check_history_undo(&self, index: usize) -> Result<super::history::Undo, String> {
        use super::history::Undo;

        let Some(change) = self.history.entries().get(index) else {
            return Ok(Undo::Missing);
        };
        if self.dirty {
            return Err("unsaved settings".to_string());
        }
        let backend = self.backend.as_ref().ok_or_else(|| "the settings service is not connected".to_string())?;
        let fresh = values_of(&Self::fresh(backend)?);
        let current = fresh.get(&qualified(change.setting.key()));
        if current.is_some_and(|value| !value.is_string()) {
            return Ok(Undo::Conflict);
        }
        Ok(self.history.prepare_undo(index, current.and_then(Value::as_str)))
    }

    fn item(&self, table: &str, key: &str) -> Option<&Item> {
        self.doc.get(table)?.get(key)
    }

    #[must_use]
    pub fn get_str(&self, table: &str, key: &str) -> Option<&str> {
        self.item(table, key)?.as_str()
    }

    #[must_use]
    pub fn get_bool(&self, table: &str, key: &str) -> Option<bool> {
        self.item(table, key)?.as_bool()
    }

    #[must_use]
    pub fn get_int(&self, table: &str, key: &str) -> Option<i64> {
        self.item(table, key)?.as_integer()
    }

    #[must_use]
    pub fn get_float(&self, table: &str, key: &str) -> Option<f64> {
        float(self.item(table, key)?)
    }

    fn table_mut(&mut self, name: &str) -> &mut dyn toml_edit::TableLike {
        let item = self.doc.as_table_mut().entry(name).or_insert_with(|| Item::Table(Table::new()));
        if item.as_table_like().is_none() {
            *item = Item::Table(Table::new());
        }
        item.as_table_like_mut().expect("the item was just made a table")
    }

    fn set(&mut self, table: &str, key: &str, mut item: Item) {
        if self.error.is_some() {
            return;
        }
        let target = self.table_mut(table);
        let old = target.get(key).and_then(Item::as_value);
        if old.map(bare) == item.as_value().map(bare) {
            return;
        }
        if let (Some(old), Some(new)) = (old, item.as_value_mut()) {
            *new.decor_mut() = old.decor().clone();
        }
        target.insert(key, item);
        self.dirty = true;
    }

    pub(crate) fn set_str(&mut self, table: &str, key: &str, text: &str) {
        self.set(table, key, value(text));
    }

    pub fn set_bool(&mut self, table: &str, key: &str, flag: bool) {
        self.set(table, key, value(flag));
    }

    pub(crate) fn set_int(&mut self, table: &str, key: &str, number: i64) {
        self.set(table, key, value(number));
    }

    pub fn set_float(&mut self, table: &str, key: &str, number: f64) {
        self.set(table, key, value(round_to(number, 0.01)));
    }

    #[must_use]
    pub fn get_str_array(&self, table: &str, key: &str) -> Vec<String> {
        self.item(table, key)
            .and_then(Item::as_array)
            .map(|array| array.iter().filter_map(|value| value.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    pub fn set_str_array(&mut self, table: &str, key: &str, values: &[String]) {
        let array: toml_edit::Array = values.iter().map(String::as_str).collect();
        self.set(table, key, value(array));
    }

    #[must_use]
    pub(crate) fn int_or(&self, table: &str, key: &str, fallback: i64) -> i64 {
        self.get_int(table, key).unwrap_or(fallback)
    }

    #[must_use]
    pub(crate) fn bool_or(&self, table: &str, key: &str, fallback: bool) -> bool {
        self.get_bool(table, key).unwrap_or(fallback)
    }

    #[must_use]
    pub(crate) fn str_or(&self, table: &str, key: &str, fallback: &str) -> String {
        self.get_str(table, key).unwrap_or(fallback).to_string()
    }

    #[must_use]
    pub fn optional_str(&self, table: &str, key: &str) -> Option<String> {
        self.get_str(table, key).filter(|text| !text.trim().is_empty()).map(str::to_string)
    }

    pub fn set_optional_str(&mut self, table: &str, key: &str, text: Option<&str>) {
        match text.filter(|text| !text.trim().is_empty()) {
            Some(text) => self.set_str(table, key, text),
            None => self.remove(table, key),
        }
    }

    #[must_use]
    pub fn autostart(&self) -> Vec<String> {
        self.get_str_array("general", "autostart")
    }

    pub fn remove(&mut self, table: &str, key: &str) {
        if self.error.is_some() {
            return;
        }
        if let Some(target) = self.doc.get_mut(table).and_then(Item::as_table_like_mut)
            && target.remove(key).is_some()
        {
            self.dirty = true;
        }
    }

    #[must_use]
    pub fn appearance(&self) -> Appearance {
        match self.get_str("topbar", "appearance") {
            Some("light") => Appearance::Light,
            _ => Appearance::Dark,
        }
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.set_str("topbar", "appearance", appearance_key(appearance));
    }

    #[must_use]
    pub(crate) fn appearance_scheduled(&self) -> bool {
        self.bool_or("topbar", "appearance-schedule", false)
    }

    #[must_use]
    pub fn appearance_at(&self, minute_of_day: Option<u16>) -> Appearance {
        match minute_of_day.filter(|_| self.appearance_scheduled()) {
            Some(minute) => glide_sdk::theme::Appearance::scheduled(minute).into(),
            None => self.appearance(),
        }
    }

    #[must_use]
    pub fn accent(&self) -> Accent {
        let key = self.get_str("topbar", "accent").unwrap_or("blue");
        Accent::ALL.iter().copied().find(|accent| accent_key(*accent) == key).unwrap_or_default()
    }

    #[must_use]
    pub(crate) fn icon_theme(&self) -> String {
        glide_sdk::theme::icons::resolve(
            self.optional_str("dock", "icon-theme").as_deref(),
            self.appearance_at(glide_config::local_minute()).into(),
            self.accent().into(),
            &super::apps::theme_dirs(),
        )
    }

    pub fn set_accent(&mut self, accent: Accent) {
        self.set_str("topbar", "accent", accent_key(accent));
    }

    #[must_use]
    pub fn language(&self) -> Lang {
        self.language_choice().unwrap_or(self.system_language)
    }

    #[must_use]
    pub fn language_choice(&self) -> Option<Lang> {
        self.get_str("general", "language").and_then(Lang::from_key)
    }

    #[must_use]
    pub(crate) const fn system_language(&self) -> Lang {
        self.system_language
    }

    #[must_use]
    pub const fn with_system_language(mut self, lang: Lang) -> Self {
        self.system_language = lang;
        self
    }

    pub fn set_language(&mut self, lang: Option<Lang>) {
        match lang {
            Some(lang) => self.set_str("general", "language", lang.key()),
            None => self.remove("general", "language"),
        }
    }

    #[must_use]
    pub fn wallpaper(&self) -> Option<PathBuf> {
        self.get_str("general", "wallpaper").filter(|path| !path.is_empty()).map(PathBuf::from)
    }

    pub fn set_wallpaper(&mut self, path: Option<&Path>) {
        match path {
            Some(path) => self.set_str("general", "wallpaper", &path.to_string_lossy()),
            None => self.remove("general", "wallpaper"),
        }
    }

    #[must_use]
    pub fn output_wallpaper(&self, monitor: impl Into<Monitor>) -> Option<PathBuf> {
        let path = self.output_table(&monitor.into())?.get("wallpaper")?.as_str()?;
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    pub fn set_output_wallpaper(&mut self, monitor: impl Into<Monitor>, path: Option<&Path>) {
        let monitor = monitor.into();
        if self.error.is_some() || self.output_wallpaper(monitor.clone()).as_deref() == path {
            return;
        }
        let table = self.output_table_mut(&monitor);
        if let Some(path) = path {
            table.insert("wallpaper", value(path.to_string_lossy().as_ref()));
        } else {
            table.remove("wallpaper");
        }
        self.dirty = true;
    }

    #[must_use]
    pub fn wallpaper_folder(&self) -> Option<PathBuf> {
        self.get_str("general", "wallpaper-folder").filter(|path| !path.is_empty()).map(PathBuf::from)
    }

    #[must_use]
    pub fn wallpaper_fit(&self) -> WallpaperFit {
        self.get_str("general", "wallpaper-fit").and_then(WallpaperFit::from_key).unwrap_or_default()
    }

    pub fn set_wallpaper_fit(&mut self, fit: WallpaperFit) {
        self.set_str("general", "wallpaper-fit", fit.key());
    }

    #[must_use]
    pub fn animations_enabled(&self) -> bool {
        self.bool_or("animations", "enabled", true)
    }

    #[must_use]
    pub fn animation_speed(&self) -> f64 {
        self.get_float("animations", "speed").unwrap_or(1.0)
    }

    #[must_use]
    pub(crate) fn respect_system_motion(&self) -> bool {
        self.bool_or("animations", "respect-system", true)
    }

    #[must_use]
    pub fn night_light_schedule(&self) -> bool {
        self.bool_or("night-light", "schedule", false)
    }

    #[must_use]
    pub fn night_light_sunset(&self) -> bool {
        self.bool_or("night-light", "sunset", false)
    }

    #[must_use]
    pub fn night_light_from(&self) -> String {
        self.str_or("night-light", "from", "20:00")
    }

    #[must_use]
    pub fn night_light_to(&self) -> String {
        self.str_or("night-light", "to", "07:00")
    }

    fn keyboard_or(&self, key: &str, fallback: fn(&glide_config::SystemKeyboard) -> &str) -> String {
        self.str_or("input", key, fallback(system_keyboard()))
    }

    #[must_use]
    pub fn xkb_layout(&self) -> String {
        self.keyboard_or("xkb-layout", |keyboard| &keyboard.layout)
    }

    #[must_use]
    pub fn xkb_variant(&self) -> String {
        self.keyboard_or("xkb-variant", |keyboard| &keyboard.variant)
    }

    #[must_use]
    pub fn xkb_options(&self) -> String {
        self.keyboard_or("xkb-options", |keyboard| &keyboard.options)
    }

    #[must_use]
    pub fn repeat_delay(&self) -> i64 {
        self.int_or("input", "repeat-delay", DEFAULT_REPEAT_DELAY)
    }

    #[must_use]
    pub fn repeat_rate(&self) -> i64 {
        self.int_or("input", "repeat-rate", DEFAULT_REPEAT_RATE)
    }

    #[must_use]
    pub fn tap_to_click(&self) -> bool {
        self.bool_or("input", "tap-to-click", true)
    }

    #[must_use]
    pub fn natural_scroll(&self) -> bool {
        self.bool_or("input", "natural-scroll", false)
    }

    #[must_use]
    pub fn accel_profile(&self) -> AccelProfile {
        match self.get_str("input", "accel-profile") {
            Some("flat") => AccelProfile::Flat,
            _ => AccelProfile::Adaptive,
        }
    }

    #[must_use]
    pub fn accel_speed(&self) -> f64 {
        self.get_float("input", "accel-speed").unwrap_or(0.0)
    }

    fn outputs(&self) -> Option<&ArrayOfTables> {
        self.doc.get("output")?.as_array_of_tables()
    }

    #[must_use]
    pub fn output_scale(&self, monitor: impl Into<Monitor>) -> Option<f64> {
        float(self.output_table(&monitor.into())?.get("scale")?)
    }

    pub fn set_output_scale(&mut self, monitor: impl Into<Monitor>, scale: f64) {
        let monitor = monitor.into();
        if self.error.is_some() || self.output_scale(monitor.clone()) == Some(scale) {
            return;
        }
        self.output_table_mut(&monitor).insert("scale", value(scale));
        self.dirty = true;
    }

    fn output_table(&self, monitor: &Monitor) -> Option<&Table> {
        let tables = self.outputs()?;
        tables.get(monitor.find_in(tables)?)
    }

    #[must_use]
    pub fn output_mode(&self, monitor: impl Into<Monitor>) -> Option<String> {
        self.output_table(&monitor.into())?.get("mode").and_then(Item::as_str).map(str::to_string)
    }

    #[must_use]
    pub fn output_position(&self, monitor: impl Into<Monitor>) -> Option<(i64, i64)> {
        let array = self.output_table(&monitor.into())?.get("position")?.as_array()?;
        Some((array.get(0)?.as_integer()?, array.get(1)?.as_integer()?))
    }

    fn output_table_mut(&mut self, monitor: &Monitor) -> &mut Table {
        let root = self.doc.as_table_mut();
        let item = root.entry("output").or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
        if item.as_array_of_tables().is_none() {
            *item = Item::ArrayOfTables(ArrayOfTables::new());
        }
        let array = item.as_array_of_tables_mut().expect("the item was just made an array of tables");
        let index = monitor.own_in(array).unwrap_or_else(|| {
            let mut table = monitor.find_in(array).and_then(|index| array.get(index)).cloned().unwrap_or_default();
            table.insert("name", value(monitor.name.as_str()));
            array.push(table);
            array.len() - 1
        });
        array.get_mut(index).expect("the index points inside the array")
    }

    pub(crate) fn tag_output(&mut self, monitor: impl Into<Monitor>) {
        let monitor = monitor.into();
        let known = |text: &str| !text.trim().is_empty() && text.trim() != "Unknown";
        if self.error.is_some() || !known(&monitor.make) || !known(&monitor.model) {
            return;
        }
        let Some(tables) = self.doc.get_mut("output").and_then(Item::as_array_of_tables_mut) else { return };
        let Some(table) = monitor.find_in(tables).and_then(|index| tables.get_mut(index)) else { return };
        let mut changed = false;
        for (key, text) in [("make", monitor.make.trim()), ("model", monitor.model.trim())] {
            if table.get(key).and_then(Item::as_str) != Some(text) {
                table.insert(key, value(text));
                changed = true;
            }
        }
        self.dirty |= changed;
    }

    pub fn set_output_mode(&mut self, monitor: impl Into<Monitor>, mode: Option<&str>) {
        let monitor = monitor.into();
        if self.error.is_some() || self.output_mode(monitor.clone()).as_deref() == mode {
            return;
        }
        let table = self.output_table_mut(&monitor);
        if let Some(mode) = mode {
            table.insert("mode", value(mode));
        } else {
            table.remove("mode");
        }
        self.dirty = true;
    }

    #[must_use]
    pub fn output_rotation(&self, monitor: impl Into<Monitor>) -> i64 {
        self.output_table(&monitor.into()).and_then(|table| table.get("rotation")?.as_integer()).unwrap_or(0)
    }

    pub fn set_output_rotation(&mut self, monitor: impl Into<Monitor>, degrees: i64) {
        let monitor = monitor.into();
        if self.error.is_some() || self.output_rotation(monitor.clone()) == degrees {
            return;
        }
        let table = self.output_table_mut(&monitor);
        if degrees == 0 {
            table.remove("rotation");
        } else {
            table.insert("rotation", value(degrees));
        }
        self.dirty = true;
    }

    pub fn set_output_positions<M: Clone + Into<Monitor>>(&mut self, positions: &[(M, i64, i64)]) {
        if self.error.is_some() {
            return;
        }
        for (monitor, x, y) in positions {
            let monitor = monitor.clone().into();
            if self.output_position(monitor.clone()) == Some((*x, *y)) {
                continue;
            }
            let array: toml_edit::Array = [*x, *y].into_iter().collect();
            self.output_table_mut(&monitor).insert("position", value(array));
            self.dirty = true;
        }
    }

    #[must_use]
    pub(crate) fn output_snapshot(&self, monitor: &Monitor) -> Option<Table> {
        self.output_table(monitor).cloned()
    }

    pub(crate) fn restore_output(&mut self, monitor: &Monitor, snapshot: Option<&Table>) {
        let current = self.output_table(monitor).map(ToString::to_string);
        if self.error.is_some() || current == snapshot.map(ToString::to_string) {
            return;
        }
        if let Some(saved) = snapshot.filter(|saved| monitor.owns(saved)) {
            *self.output_table_mut(monitor) = saved.clone();
        } else if let Some(array) = self.doc.get_mut("output").and_then(Item::as_array_of_tables_mut) {
            if let Some(index) = monitor.own_in(array) {
                array.remove(index);
            }
            if array.is_empty() {
                self.doc.as_table_mut().remove("output");
            }
        }
        self.dirty = true;
    }

    #[must_use]
    pub fn night_light_temperature(&self) -> i64 {
        self.int_or("night-light", "temperature", DEFAULT_NIGHT_LIGHT_KELVIN)
    }

    #[must_use]
    pub fn root_item(&self, key: &str) -> Option<&Item> {
        self.doc.get(key)
    }

    pub(crate) fn set_root_item(&mut self, key: &str, item: Item) {
        if self.error.is_some() {
            return;
        }
        if self.doc.get(key).map(ToString::to_string) == Some(item.to_string()) {
            return;
        }
        self.doc.as_table_mut().insert(key, item);
        self.dirty = true;
    }

    pub(crate) fn remove_root_item(&mut self, key: &str) {
        if self.error.is_some() {
            return;
        }
        if self.doc.as_table_mut().remove(key).is_some() {
            self.dirty = true;
        }
    }
}

pub(crate) fn write_atomic(target: &Path, contents: &[u8]) -> std::io::Result<()> {
    glide_config::write_atomic(target, contents, 0o644)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_made_during_a_save_wait_for_the_next_one() {
        let backend = Backend::memory_from_toml("[topbar]\naccent = \"blue\"\n");
        let mut config = ConfigStore::with_backend(backend.clone());
        config.set_accent(Accent::Malachite);
        let save = config.begin_save().expect("writable").expect("an edit to save");
        assert!(config.is_saving() && !config.is_dirty());
        config.set_bool("dock", "enabled", false);
        assert!(config.begin_save().expect("writable").is_none(), "one write at a time");
        assert!(!config.apply_fresh(ConfigStore::fresh(&backend)), "the old values do not come back");
        config.finish_save(Some(save.run())).expect("saved");
        assert_eq!(config.history().entries().len(), 1);
        let next = config.begin_save().expect("writable").expect("the edit made meanwhile");
        config.finish_save(Some(next.run())).expect("saved");
        let stored = ConfigStore::with_backend(backend);
        assert_eq!(stored.get_bool("dock", "enabled"), Some(false));
        assert_ne!(stored.get_str("topbar", "accent"), Some("blue"));
    }

    #[test]
    fn a_refused_save_returns_to_the_stored_settings() {
        let backend = Backend::memory_from_toml("[topbar]\naccent = \"blue\"\n");
        let mut config = ConfigStore::with_backend(backend.clone());
        let mut other = ConfigStore::with_backend(backend);
        other.set_accent(Accent::Amethyst);
        other.save().expect("saved");
        config.set_accent(Accent::Malachite);
        let save = config.begin_save().expect("writable").expect("an edit to save");
        assert!(config.finish_save(Some(save.run())).is_err());
        assert!(!config.is_saving() && !config.is_dirty());
        assert_eq!(config.get_str("topbar", "accent"), other.get_str("topbar", "accent"));
    }
}
