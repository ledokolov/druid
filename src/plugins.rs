//! Плагины: папки в `<данные Druid>/plugins/<id>/` с файлом `plugin.json`.
//!
//! ```json
//! {
//!   "name": "Время чтения",
//!   "version": "1.0",
//!   "description": "Показывает, сколько минут читать статью",
//!   "matches": ["*://*.habr.com/*", "<all_urls>"],
//!   "exclude": ["*://mail.example.com/*"],
//!   "scripts": ["content.js"],
//!   "styles": ["style.css"],
//!   "run_at": "document_end"
//! }
//! ```
//!
//! Скрипты и стили встраиваются в подходящие страницы (только https/http, только главный фрейм).
//! Плагину доступен объект `druidPlugin`: `id`, `name`, `storage` (своё хранилище в localStorage
//! сайта) и `log()`. Особых прав у плагина нет — он делает со страницей то же, что её собственный
//! скрипт, и не может управлять браузером.

use std::{fs, path::{Path, PathBuf}};

use serde::{Deserialize, Serialize};

use crate::storage;

/// Не читаем огромные файлы, сколько бы их ни положили.
const MAX_FILE: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
struct Manifest {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    matches: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    scripts: Vec<String>,
    #[serde(default)]
    styles: Vec<String>,
    #[serde(default)]
    run_at: String,
}

/// Плагин, как его видит страница настроек.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub matches: Vec<String>,
    pub enabled: bool,
    /// Ошибка в плагине — тогда он не подключается.
    pub error: String,
}

/// Загруженный плагин: сведения и готовый код для страниц.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub info: Info,
    code: String,
}

pub fn dir() -> PathBuf {
    let dir = storage::data_dir().join("plugins");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Найти все плагины. `disabled` — выключенные в настройках.
pub fn scan(disabled: &[String]) -> Vec<Plugin> {
    scan_dir(&dir(), disabled)
}

fn scan_dir(root: &Path, disabled: &[String]) -> Vec<Plugin> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("plugin.json").is_file()).collect();
    dirs.sort();
    dirs.iter().map(|d| load(d, disabled)).collect()
}

fn load(dir: &Path, disabled: &[String]) -> Plugin {
    let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut info = Info {
        id: id.clone(),
        name: id.clone(),
        version: String::new(),
        description: String::new(),
        matches: Vec::new(),
        enabled: !disabled.contains(&id),
        error: String::new(),
    };
    match read_plugin(dir, &id) {
        Ok((manifest, code)) => {
            info.name = manifest.name;
            info.version = manifest.version;
            info.description = manifest.description;
            info.matches = manifest.matches;
            Plugin { info, code }
        }
        Err(e) => {
            info.error = e;
            Plugin { info, code: String::new() }
        }
    }
}

/// Прочитать файл плагина, не выходя за его папку.
fn read_file(dir: &Path, rel: &str) -> Result<String, String> {
    if rel.is_empty() || rel.contains("..") || Path::new(rel).is_absolute() {
        return Err(format!("недопустимый путь «{rel}»"));
    }
    let path = dir.join(rel);
    let meta = fs::metadata(&path).map_err(|_| format!("нет файла «{rel}»"))?;
    if meta.len() > MAX_FILE {
        return Err(format!("файл «{rel}» больше 2 МБ"));
    }
    fs::read_to_string(&path).map_err(|_| format!("файл «{rel}» не в UTF-8"))
}

fn read_plugin(dir: &Path, id: &str) -> Result<(Manifest, String), String> {
    let text = read_file(dir, "plugin.json")?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("ошибка в plugin.json: {e}"))?;
    if manifest.name.trim().is_empty() {
        return Err("в plugin.json нет name".into());
    }
    if manifest.matches.is_empty() {
        return Err("в plugin.json нет matches — непонятно, на каких сайтах работать".into());
    }
    if manifest.scripts.is_empty() && manifest.styles.is_empty() {
        return Err("в plugin.json нет ни scripts, ни styles".into());
    }
    let scripts = manifest.scripts.iter().map(|f| read_file(dir, f)).collect::<Result<Vec<_>, _>>()?;
    let styles = manifest.styles.iter().map(|f| read_file(dir, f)).collect::<Result<Vec<_>, _>>()?;
    let code = wrap(id, &manifest, &scripts, &styles);
    Ok((manifest, code))
}

/// Обернуть плагин: проверка адреса, момент запуска, изоляция ошибок.
fn wrap(id: &str, m: &Manifest, scripts: &[String], styles: &[String]) -> String {
    let js = |v: &dyn erased::Json| v.json();
    let run_at = match m.run_at.as_str() {
        "document_start" => "start",
        "document_idle" => "idle",
        _ => "end",
    };
    let body: String = scripts
        .iter()
        .map(|s| format!("try {{\n{s}\n}} catch (e) {{ druidPlugin.log('ошибка:', e); }}\n"))
        .collect();
    format!(
        r#"(() => {{
  const id = {id}, name = {name}, matches = {matches}, exclude = {exclude}, styles = {styles};
  if (!__druidPluginMatch(location.href, matches, exclude)) return;
  const prefix = 'druid-plugin:' + id + ':';
  const druidPlugin = Object.freeze({{
    id, name,
    log: (...a) => console.log('[' + name + ']', ...a),
    storage: Object.freeze({{
      get: (k, d) => {{ try {{ const v = localStorage.getItem(prefix + k); return v === null ? d : JSON.parse(v); }} catch (_) {{ return d; }} }},
      set: (k, v) => {{ try {{ localStorage.setItem(prefix + k, JSON.stringify(v)); }} catch (_) {{}} }},
      remove: (k) => {{ try {{ localStorage.removeItem(prefix + k); }} catch (_) {{}} }},
    }}),
  }});
  const addStyles = () => {{
    for (const css of styles) {{
      const el = document.createElement('style');
      el.dataset.druidPlugin = id;
      el.textContent = css;
      (document.head || document.documentElement).append(el);
    }}
  }};
  const run = () => {{
{body}  }};
  const when = {run_at};
  if (styles.length) {{ document.documentElement ? addStyles() : document.addEventListener('DOMContentLoaded', addStyles); }}
  if (when === 'start') run();
  else if (when === 'end') document.readyState === 'loading' ? document.addEventListener('DOMContentLoaded', run) : run();
  else document.readyState === 'complete' ? setTimeout(run) : addEventListener('load', () => setTimeout(run));
}})();
"#,
        id = js(&id),
        name = js(&m.name),
        matches = js(&m.matches),
        exclude = js(&m.exclude),
        styles = js(&styles),
        run_at = js(&run_at),
    )
}

/// Маленький помощник: сериализовать что угодно в JSON-литерал для скрипта.
mod erased {
    pub trait Json {
        fn json(&self) -> String;
    }
    impl<T: serde::Serialize + ?Sized> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).unwrap_or_else(|_| "null".into())
        }
    }
}

/// Проверка адреса по шаблонам вида `*://*.example.com/*` и `<all_urls>`.
const MATCHER: &str = r#"
window.__druidPluginMatch = window.__druidPluginMatch || function (url, matches, exclude) {
  if (!/^https?:/.test(url) || window.top !== window) return false;
  const test = (p) => {
    if (p === '<all_urls>') return true;
    const re = '^' + p.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*') + '$';
    try { return new RegExp(re).test(url); } catch (_) { return false; }
  };
  return matches.some(test) && !exclude.some(test);
};
"#;

/// Код всех включённых плагинов — встраивается в каждую новую страницу.
pub fn init_script(plugins: &[Plugin]) -> String {
    let active: Vec<&Plugin> = plugins.iter().filter(|p| p.info.enabled && p.info.error.is_empty()).collect();
    if active.is_empty() {
        return String::new();
    }
    let mut out = String::from(MATCHER);
    for p in active {
        out.push_str(&p.code);
    }
    out
}

/// Пример, который кладётся в пустую папку плагинов, — чтобы было с чего начать.
pub fn install_example() {
    // Метка, что пример уже ставили: если пользователь его удалил, обратно не кладём.
    let marker = dir().join(".example-installed");
    if marker.exists() {
        return;
    }
    let _ = fs::write(&marker, "");
    let target = dir().join("reading-time");
    if target.exists() {
        return;
    }
    let _ = fs::create_dir_all(&target);
    let _ = fs::write(target.join("plugin.json"), EXAMPLE_MANIFEST);
    let _ = fs::write(target.join("content.js"), EXAMPLE_SCRIPT);
    let _ = fs::write(target.join("style.css"), EXAMPLE_STYLE);
}

const EXAMPLE_MANIFEST: &str = r#"{
  "name": "Время чтения",
  "version": "1.0",
  "description": "Пример плагина: показывает в углу статьи, сколько минут её читать.",
  "matches": ["<all_urls>"],
  "scripts": ["content.js"],
  "styles": ["style.css"],
  "run_at": "document_idle"
}
"#;

const EXAMPLE_SCRIPT: &str = r#"// Пример плагина Druid. Доступно: druidPlugin.id, .name, .log(), .storage.get/set/remove.
const article = document.querySelector('article') || document.querySelector('main');
if (article) {
  const words = (article.innerText || '').trim().split(/\s+/).length;
  if (words > 300) {
    const minutes = Math.max(1, Math.round(words / 200));
    const badge = document.createElement('div');
    badge.className = 'druid-reading-time';
    badge.textContent = `≈ ${minutes} мин чтения`;
    badge.title = 'Плагин «Время чтения» — нажмите, чтобы скрыть';
    badge.onclick = () => badge.remove();
    document.body.append(badge);
  }
}
"#;

const EXAMPLE_STYLE: &str = r#".druid-reading-time {
  position: fixed; right: 16px; bottom: 16px; z-index: 2147483647;
  padding: 6px 12px; border-radius: 999px;
  background: rgba(20, 22, 28, .88); color: #fff;
  font: 600 12px/1.4 -apple-system, "Segoe UI", sans-serif;
  cursor: pointer; box-shadow: 0 4px 16px rgba(0, 0, 0, .25);
}
"#;

/// Открыть папку плагинов в файловом менеджере.
pub fn open_folder() {
    let path = dir();
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    if let Err(e) = std::process::Command::new(cmd).arg(&path).spawn() {
        eprintln!("druid: не удалось открыть папку плагинов: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin_dir(name: &str, manifest: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("druid-plugins-{}-{name}", std::process::id()));
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plugin.json"), manifest).unwrap();
        for (f, text) in files {
            fs::write(dir.join(f), text).unwrap();
        }
        root
    }

    #[test]
    fn loads_valid_plugin() {
        let root = plugin_dir("good", r#"{"name":"Хорошо","matches":["*://*.example.com/*"],"scripts":["a.js"],"styles":["a.css"]}"#, &[("a.js", "console.log(1)"), ("a.css", "body{}")]);
        let found = scan_dir(&root, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].info.error, "");
        assert!(found[0].info.enabled);
        let script = init_script(&found);
        assert!(script.contains("__druidPluginMatch") && script.contains("console.log(1)") && script.contains(r#""body{}""#));
        assert_eq!(init_script(&scan_dir(&root, &["good".into()])), "");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_bad_plugins() {
        let root = plugin_dir("escape", r#"{"name":"Побег","matches":["<all_urls>"],"scripts":["../../secret.js"]}"#, &[]);
        assert!(scan_dir(&root, &[])[0].info.error.contains("недопустимый путь"));
        let _ = fs::remove_dir_all(root);

        let root = plugin_dir("nomatch", r#"{"name":"Без сайтов","scripts":["a.js"]}"#, &[("a.js", "")]);
        assert!(scan_dir(&root, &[])[0].info.error.contains("matches"));
        assert_eq!(init_script(&scan_dir(&root, &[])), "");
        let _ = fs::remove_dir_all(root);

        let root = plugin_dir("broken", "{oops", &[]);
        assert!(scan_dir(&root, &[])[0].info.error.contains("plugin.json"));
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod print_example {
    /// Вывести код примера целиком — чтобы проверить его в браузере.
    #[test]
    #[ignore]
    fn print_example_script() {
        let root = std::env::temp_dir().join("druid-plugin-print");
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("reading-time");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), super::EXAMPLE_MANIFEST).unwrap();
        std::fs::write(dir.join("content.js"), super::EXAMPLE_SCRIPT).unwrap();
        std::fs::write(dir.join("style.css"), super::EXAMPLE_STYLE).unwrap();
        let plugins = super::scan_dir(&root, &[]);
        std::fs::write(std::env::var("OUT").unwrap(), super::init_script(&plugins)).unwrap();
    }
}
