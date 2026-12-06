use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;
use serde_json::{Map, Value, json};

use crate::config::LocalizationConfig;
use crate::locale::is_valid_locale_tag;
use crate::translator::Translator;

/// Scaffold a starter `lang/` directory with default English translation files.
#[command("lang:publish")]
pub async fn publish_lang(
    /// Overwrite existing starter files if they already exist.
    #[arg(long)]
    force: bool,
    config: Section<LocalizationConfig>,
    translator: Inject<Translator>,
    console: &mut Console,
) -> laravel::Result<()> {
    let root = translator.loader().directory();
    let default_locale = ensure_locale_tag(&config.locale, "APP_LOCALE")?;
    let locale_dir = root.join(default_locale);

    fs::create_dir_all(&locale_dir)?;

    let files = [
        (
            root.join(format!("{default_locale}.json")),
            serde_json::to_string_pretty(&json!({
                "Welcome to our application!": "Welcome to our application!"
            }))?,
        ),
        (
            locale_dir.join("messages.json"),
            serde_json::to_string_pretty(&json!({
                "welcome": "Welcome, :name!",
                "apples": "{0} There are none|[1,19] There are some|[20,*] There are many"
            }))?,
        ),
    ];

    for (path, contents) in files {
        if path.exists() && !force {
            console.info(format!("Skipped existing file `{}`.", path.display()));
            continue;
        }

        fs::write(&path, format!("{contents}\n"))?;
        console.success(format!("Published `{}`.", path.display()));
    }

    translator.loader().clear_cache();
    Ok(())
}

/// Report translation keys present in the source locale that are missing from a target locale.
#[command("lang:missing")]
pub async fn missing_translations(
    /// Target locale to check (for example, `es`).
    target: String,
    /// Source locale to compare against (defaults to `APP_LOCALE`).
    #[arg(long)]
    source: Option<String>,
    config: Section<LocalizationConfig>,
    translator: Inject<Translator>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let source_locale = source.unwrap_or_else(|| config.locale.clone());
    ensure_locale_tag(&target, "target")?;
    ensure_locale_tag(&source_locale, "--source")?;
    let root = translator.loader().directory();

    let source_keys = collect_locale_keys(root, &source_locale)?;
    let target_keys = collect_locale_keys(root, &target)?;

    let missing: Vec<&String> = source_keys.difference(&target_keys).collect();

    if missing.is_empty() {
        console.success(format!(
            "No missing translation keys for `{target}` compared to `{source_locale}`."
        ));
        return Ok(0);
    }

    console.info(format!(
        "Found {} missing key(s) in `{target}` (compared to `{source_locale}`):",
        missing.len()
    ));

    for key in missing {
        console.line(format!("  - {key}"));
    }

    Ok(1)
}

/// Automatically translate missing keys for a target locale using the configured machine
/// translator (LibreTranslate by default).
///
/// `:placeholders` are protected from translation, and pluralization lines are translated
/// segment by segment with their `{n}` / `[a,b]` selectors kept intact. A translation that comes
/// back with altered placeholders is skipped (and reported) rather than written.
#[cfg(feature = "libretranslate")]
#[command("lang:translate")]
pub async fn translate_locale(
    /// Target locale to generate or update (for example, `es`).
    target: String,
    /// Source locale to translate from (defaults to `APP_LOCALE`).
    #[arg(long)]
    source: Option<String>,
    /// Re-translate keys that already exist in the target locale.
    #[arg(long)]
    force: bool,
    config: Section<LocalizationConfig>,
    translator: Inject<Translator>,
    machine: Inject<dyn crate::MachineTranslator>,
    console: &mut Console,
) -> laravel::Result<()> {
    let source_locale = source.unwrap_or_else(|| config.locale.clone());
    ensure_locale_tag(&target, "target")?;
    ensure_locale_tag(&source_locale, "--source")?;
    let root = translator.loader().directory();

    // Map application locale tags to the provider's codes (`es_MX` -> `es`, `pt_BR` -> `pt-BR`).
    let languages = machine.languages().await.unwrap_or_else(|error| {
        tracing::debug!(%error, "Could not list machine translation languages");
        Vec::new()
    });
    let job = machine_translate::Job {
        machine: &*machine,
        source: crate::libretranslate::resolve_language_code(&source_locale, &languages),
        target: crate::libretranslate::resolve_language_code(&target, &languages),
        force,
    };

    let mut files = Vec::new();
    let flat_source = root.join(format!("{source_locale}.json"));
    if flat_source.is_file() {
        files.push((flat_source, root.join(format!("{target}.json"))));
    }

    let source_dir = root.join(&source_locale);
    if source_dir.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(&source_dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()?;
        entries.sort();

        for path in entries {
            if path.extension().and_then(OsStr::to_str) == Some("json")
                && let Some(name) = path.file_name()
            {
                let target_path = root.join(&target).join(name);
                files.push((path, target_path));
            }
        }
    }

    let mut totals = machine_translate::Outcome::default();
    let mut failure = None;
    for (source_path, target_path) in files {
        let result = job.translate_file(&source_path, &target_path).await;
        translator.loader().clear_cache();

        // Report what the file got, even when a batch failed part-way through it.
        let (outcome, error) = result?;
        for key in &outcome.skipped {
            console.warn(format!(
                "Skipped `{key}` in `{}`: the translation changed its placeholders.",
                target_path.display()
            ));
        }
        for key in &outcome.conflicts {
            console.warn(format!(
                "Kept `{key}` in `{}`: it is a string there but a group in the source; pass --force to replace it.",
                target_path.display()
            ));
        }
        totals.translated += outcome.translated;
        totals.skipped.extend(outcome.skipped);
        totals.conflicts.extend(outcome.conflicts);

        if let Some(error) = error {
            failure = Some(error);
            break;
        }
    }

    if let Some(error) = failure {
        console.warn(format!(
            "Saved {} translated string(s) before the error; run the command again to continue.",
            totals.translated
        ));
        return Err(error);
    }

    console.success(format!(
        "Translated {} string(s) from `{source_locale}` to `{target}`.",
        totals.translated
    ));
    if !totals.skipped.is_empty() {
        console.warn(format!(
            "{} string(s) need a manual translation (see warnings above).",
            totals.skipped.len()
        ));
    }

    Ok(())
}

/// Rejects locale arguments that aren't plain locale tags, so commands never read or write files
/// outside the `lang/` directory.
fn ensure_locale_tag<'a>(tag: &'a str, argument: &str) -> laravel::Result<&'a str> {
    if is_valid_locale_tag(tag) {
        Ok(tag)
    } else {
        Err(laravel::Error::msg(format!(
            "`{tag}` (from {argument}) is not a valid locale: use letters, digits, `-` and `_` only, such as `es` or `pt_BR`."
        )))
    }
}

#[cfg(feature = "libretranslate")]
mod machine_translate {
    use std::fs;
    use std::path::Path;

    use serde_json::{Map, Value};

    use crate::MachineTranslator;
    use crate::selector::split_condition;

    /// How many texts to send per batch request.
    const BATCH_SIZE: usize = 50;

    pub(super) struct Job<'a> {
        pub machine: &'a dyn MachineTranslator,
        pub source: String,
        pub target: String,
        pub force: bool,
    }

    #[derive(Debug, Default)]
    pub(super) struct Outcome {
        /// Lines written.
        pub translated: usize,
        /// Keys whose translation changed its placeholders (not written).
        pub skipped: Vec<String>,
        /// Keys that are a group in the source but a string in the target (kept without
        /// `--force`).
        pub conflicts: Vec<String>,
    }

    /// One translation line, split into the pieces that are kept verbatim and the masked texts
    /// that are sent for translation.
    struct PreparedLine {
        /// Dotted key path inside the file.
        path: Vec<String>,
        /// `(prefix, masked body, suffix)` per `|` segment; `prefix` holds the selector and
        /// leading whitespace.
        segments: Vec<(String, String, String)>,
        /// Placeholders in mask order (`{0}` -> `placeholders[0]`).
        placeholders: Vec<String>,
    }

    impl Job<'_> {
        /// Translates the missing strings of one JSON file into `target_path`.
        ///
        /// Progress is written to `target_path` even when a batch fails, so a retry continues
        /// where the failed run stopped. A failed batch is returned next to the outcome so the
        /// caller can still report what was written and skipped; the outer `Err` is for files
        /// that can't be read, parsed, or written.
        pub(super) async fn translate_file(
            &self,
            source_path: &Path,
            target_path: &Path,
        ) -> laravel::Result<(Outcome, Option<laravel::Error>)> {
            let source_map: Map<String, Value> =
                serde_json::from_str(&fs::read_to_string(source_path)?)?;

            let mut target_map: Map<String, Value> = if target_path.is_file() {
                serde_json::from_str(&fs::read_to_string(target_path)?)?
            } else {
                Map::new()
            };

            let mut lines = Vec::new();
            let mut outcome = Outcome::default();
            collect_lines(
                &source_map,
                &mut target_map,
                &mut Vec::new(),
                self.force,
                &mut lines,
                &mut outcome.conflicts,
            );

            let result = self
                .translate_lines(&lines, &mut target_map, &mut outcome)
                .await;

            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let pretty = serde_json::to_string_pretty(&Value::Object(target_map))?;
            fs::write(target_path, format!("{pretty}\n"))?;

            Ok((outcome, result.err()))
        }

        async fn translate_lines(
            &self,
            lines: &[PreparedLine],
            target_map: &mut Map<String, Value>,
            outcome: &mut Outcome,
        ) -> laravel::Result<()> {
            for chunk in lines.chunks(BATCH_SIZE) {
                let texts: Vec<String> = chunk
                    .iter()
                    .flat_map(|line| line.segments.iter())
                    .filter(|(_, body, _)| !body.trim().is_empty())
                    .map(|(_, body, _)| body.clone())
                    .collect();

                let translated = self
                    .machine
                    .translate_many(&texts, Some(&self.source), &self.target)
                    .await?;
                if translated.len() != texts.len() {
                    return Err(laravel::Error::msg(format!(
                        "the machine translator returned {} translations for {} texts",
                        translated.len(),
                        texts.len()
                    )));
                }
                let mut translated = translated.into_iter();

                for line in chunk {
                    // Selectors stay outside the masked bodies, so a `{0}` selector is never
                    // mistaken for a placeholder token.
                    let mut seen = vec![false; line.placeholders.len()];
                    let mut output = Vec::with_capacity(line.segments.len());
                    let mut valid = true;

                    for (prefix, body, suffix) in &line.segments {
                        let text = if body.trim().is_empty() {
                            body.clone()
                        } else {
                            translated.next().unwrap_or_default()
                        };

                        match unmask(text.trim(), &line.placeholders, &mut seen) {
                            Some(text) => output.push(format!("{prefix}{text}{suffix}")),
                            None => valid = false,
                        }
                    }

                    if valid && seen.iter().all(|found| *found) {
                        insert_at(target_map, &line.path, Value::String(output.join("|")));
                        outcome.translated += 1;
                    } else {
                        outcome.skipped.push(line.path.join("."));
                    }
                }
            }

            Ok(())
        }
    }

    /// Walks `source`, copying non-string values into `target` and collecting the strings that
    /// need translating. Without `force`, a target value that is a string where the source has
    /// a group is kept, and its key is added to `conflicts`.
    fn collect_lines(
        source: &Map<String, Value>,
        target: &mut Map<String, Value>,
        path: &mut Vec<String>,
        force: bool,
        out: &mut Vec<PreparedLine>,
        conflicts: &mut Vec<String>,
    ) {
        for (key, value) in source {
            path.push(key.clone());
            match value {
                Value::String(text) => {
                    if force || target.get(key).and_then(Value::as_str).is_none() {
                        out.push(prepare(path.clone(), text));
                    }
                }
                Value::Object(nested) => {
                    if !force
                        && target
                            .get(key)
                            .is_some_and(|existing| !existing.is_object())
                    {
                        conflicts.push(path.join("."));
                    } else {
                        let entry = target
                            .entry(key.clone())
                            .or_insert_with(|| Value::Object(Map::new()));
                        if !entry.is_object() {
                            *entry = Value::Object(Map::new());
                        }
                        if let Some(nested_target) = entry.as_object_mut() {
                            collect_lines(nested, nested_target, path, force, out, conflicts);
                        }
                    }
                }
                other => {
                    if force || !target.contains_key(key) {
                        target.insert(key.clone(), other.clone());
                    }
                }
            }
            path.pop();
        }
    }

    fn prepare(path: Vec<String>, text: &str) -> PreparedLine {
        let mut placeholders = Vec::new();
        let segments = text
            .split('|')
            .map(|segment| {
                let (selector, body) = match split_condition(segment) {
                    Some((condition, body)) => {
                        let start = segment.len() - segment.trim_start().len();
                        let open = &segment[start..=start];
                        let close = if open == "{" { "}" } else { "]" };
                        (format!("{open}{condition}{close}"), body)
                    }
                    None => (String::new(), segment),
                };

                let leading = &body[..body.len() - body.trim_start().len()];
                let trailing = &body[body.trim_end().len()..];
                let prefix = if selector.is_empty() {
                    leading.to_owned()
                } else {
                    format!("{selector} ")
                };

                (
                    prefix,
                    mask(body.trim(), &mut placeholders),
                    trailing.to_owned(),
                )
            })
            .collect();

        PreparedLine {
            path,
            segments,
            placeholders,
        }
    }

    /// Replaces the parts machine translation must not touch with `{n}` tokens, recording the
    /// original text in `placeholders`:
    /// - `:placeholder` names that start at a word boundary (so `Note:Important` stays text),
    /// - literal `{digits}` text, so it can't be mistaken for a token when unmasking.
    fn mask(text: &str, placeholders: &mut Vec<String>) -> String {
        let mut output = String::with_capacity(text.len());
        let mut rest = text;

        while let Some(pos) = rest.find([':', '{']) {
            output.push_str(&rest[..pos]);
            let marker = char::from(rest.as_bytes()[pos]);
            let after = &rest[pos + 1..];

            let protected_len = if marker == ':' {
                let at_boundary = !output
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
                if at_boundary {
                    placeholder_len(after)
                } else {
                    0
                }
            } else {
                literal_token_len(after)
            };

            if protected_len == 0 {
                output.push(marker);
                rest = after;
            } else {
                output.push('{');
                output.push_str(&placeholders.len().to_string());
                output.push('}');
                placeholders.push(rest[pos..=pos + protected_len].to_owned());
                rest = &after[protected_len..];
            }
        }

        output.push_str(rest);
        output
    }

    /// Length of `digits}` at the start of `text` (the rest of a literal `{n}`), or `0`.
    fn literal_token_len(text: &str) -> usize {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && text[digits..].starts_with('}') {
            digits + 1
        } else {
            0
        }
    }

    /// Length of a placeholder name at the start of `text` (a letter or `_`, then word
    /// characters), or `0`.
    fn placeholder_len(text: &str) -> usize {
        let mut chars = text.char_indices();
        match chars.next() {
            Some((_, c)) if c.is_ascii_alphabetic() || c == '_' => {}
            _ => return 0,
        }

        chars
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_'))
            .map_or(text.len(), |(index, _)| index)
    }

    /// Restores `{n}` tokens to their placeholders, marking each in `seen`. Returns `None` when
    /// a token is duplicated or unknown; the caller checks `seen` for tokens that went missing.
    fn unmask(text: &str, placeholders: &[String], seen: &mut [bool]) -> Option<String> {
        let mut output = String::with_capacity(text.len());
        let mut rest = text;

        while let Some(open) = rest.find('{') {
            output.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();

            if digits > 0 && after[digits..].starts_with('}') {
                let index: usize = after[..digits].parse().ok()?;
                let placeholder = placeholders.get(index)?;
                if std::mem::replace(&mut seen[index], true) {
                    return None;
                }
                output.push_str(placeholder);
                rest = &after[digits + 1..];
            } else {
                output.push('{');
                rest = after;
            }
        }

        output.push_str(rest);
        Some(output)
    }

    fn insert_at(map: &mut Map<String, Value>, path: &[String], value: Value) {
        let Some((last, parents)) = path.split_last() else {
            return;
        };

        let mut current = map;
        for key in parents {
            let entry = current
                .entry(key.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            current = entry.as_object_mut().expect("just ensured an object");
        }
        current.insert(last.clone(), value);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn masks_and_restores_placeholders() {
            let mut placeholders = Vec::new();
            let masked = mask("Hi :name, it's 10:30 at :Place_2.", &mut placeholders);
            assert_eq!(masked, "Hi {0}, it's 10:30 at {1}.");
            assert_eq!(placeholders, [":name", ":Place_2"]);

            let mut seen = vec![false; 2];
            assert_eq!(
                unmask("Hola {0}, son las 10:30 en {1}.", &placeholders, &mut seen).as_deref(),
                Some("Hola :name, son las 10:30 en :Place_2.")
            );
            assert_eq!(seen, [true, true]);

            // Missing tokens are reported through `seen`...
            let mut seen = vec![false; 2];
            assert!(unmask("Hola {0}.", &placeholders, &mut seen).is_some());
            assert_eq!(seen, [true, false]);
            // ...duplicated and unknown tokens are rejected.
            assert_eq!(unmask("{0} {0} {1}", &placeholders, &mut [false; 2]), None);
            assert_eq!(unmask("{0} {1} {2}", &placeholders, &mut [false; 2]), None);
        }

        #[test]
        fn prepares_plural_segments_with_selectors() {
            let line = prepare(
                vec!["apples".into()],
                "{0} There are none|[1,19] Some (:count)|[20,*] Many",
            );
            let segments: Vec<_> = line
                .segments
                .iter()
                .map(|(p, b, s)| format!("{p}<{b}>{s}"))
                .collect();
            assert_eq!(
                segments,
                [
                    "{0} <There are none>",
                    "[1,19] <Some ({0})>",
                    "[20,*] <Many>"
                ]
            );
            assert_eq!(line.placeholders, [":count"]);
        }

        #[test]
        fn masks_only_word_boundary_placeholders_and_protects_literal_tokens() {
            let mut placeholders = Vec::new();
            let masked = mask(
                "Note:Important, step {1} of :total (:count)",
                &mut placeholders,
            );
            assert_eq!(masked, "Note:Important, step {0} of {1} ({2})");
            assert_eq!(placeholders, ["{1}", ":total", ":count"]);

            let mut seen = vec![false; 3];
            assert_eq!(
                unmask(
                    "Nota:Importante, paso {0} de {1} ({2})",
                    &placeholders,
                    &mut seen
                )
                .as_deref(),
                Some("Nota:Importante, paso {1} de :total (:count)")
            );
            assert!(seen.iter().all(|found| *found));
        }

        /// Translates by prefixing `ES:`; fails or drops a result on the scripted call.
        struct ScriptedTranslator {
            calls: std::sync::atomic::AtomicUsize,
            fail_on_call: Option<usize>,
            short_on_call: Option<usize>,
        }

        impl ScriptedTranslator {
            fn new() -> Self {
                Self {
                    calls: std::sync::atomic::AtomicUsize::new(0),
                    fail_on_call: None,
                    short_on_call: None,
                }
            }
        }

        #[async_trait::async_trait]
        impl MachineTranslator for ScriptedTranslator {
            async fn translate(
                &self,
                text: &str,
                _source: Option<&str>,
                _target: &str,
            ) -> laravel::Result<String> {
                Ok(format!("ES:{text}"))
            }

            async fn translate_many(
                &self,
                texts: &[String],
                _source: Option<&str>,
                _target: &str,
            ) -> laravel::Result<Vec<String>> {
                let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self.fail_on_call == Some(call) {
                    return Err(laravel::Error::msg("translation server unavailable"));
                }
                let mut out: Vec<String> = texts.iter().map(|t| format!("ES:{t}")).collect();
                if self.short_on_call == Some(call) {
                    out.pop();
                }
                Ok(out)
            }

            async fn detect(&self, _text: &str) -> laravel::Result<Vec<crate::DetectedLanguage>> {
                Ok(Vec::new())
            }

            async fn languages(&self) -> laravel::Result<Vec<crate::LanguageInfo>> {
                Ok(Vec::new())
            }
        }

        fn job(machine: &ScriptedTranslator, force: bool) -> Job<'_> {
            Job {
                machine,
                source: "en".into(),
                target: "es".into(),
                force,
            }
        }

        fn files(
            source: &str,
            target: Option<&str>,
        ) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let source_path = dir.path().join("en.json");
            let target_path = dir.path().join("es.json");
            fs::write(&source_path, source).unwrap();
            if let Some(target) = target {
                fs::write(&target_path, target).unwrap();
            }
            (dir, source_path, target_path)
        }

        fn read(path: &Path) -> Value {
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
        }

        #[tokio::test]
        async fn keeps_a_translated_string_where_the_source_has_a_group_unless_forced() {
            let machine = ScriptedTranslator::new();
            let source = r#"{"auth": {"failed": "Failed"}, "title": "Title"}"#;
            let (_dir, source_path, target_path) =
                files(source, Some(r#"{"auth": "Autenticación"}"#));

            let (outcome, error) = job(&machine, false)
                .translate_file(&source_path, &target_path)
                .await
                .unwrap();
            assert!(error.is_none());
            assert_eq!(outcome.conflicts, ["auth"]);
            assert_eq!(outcome.translated, 1);
            let written = read(&target_path);
            assert_eq!(written["auth"], "Autenticación");
            assert_eq!(written["title"], "ES:Title");

            let (outcome, _) = job(&machine, true)
                .translate_file(&source_path, &target_path)
                .await
                .unwrap();
            assert!(outcome.conflicts.is_empty());
            assert_eq!(read(&target_path)["auth"]["failed"], "ES:Failed");
        }

        #[tokio::test]
        async fn rejects_a_batch_with_missing_translations() {
            let machine = ScriptedTranslator {
                short_on_call: Some(0),
                ..ScriptedTranslator::new()
            };
            let (_dir, source_path, target_path) = files(r#"{"a": "One", "b": "Two"}"#, None);

            let (outcome, error) = job(&machine, false)
                .translate_file(&source_path, &target_path)
                .await
                .unwrap();
            let error = error.expect("a short batch must fail").to_string();
            assert!(error.contains("1 translations for 2 texts"), "{error}");
            assert_eq!(outcome.translated, 0);
            assert!(read(&target_path).as_object().unwrap().is_empty());
        }

        #[tokio::test]
        async fn reports_progress_and_skips_when_a_later_batch_fails() {
            let machine = ScriptedTranslator {
                fail_on_call: Some(1),
                ..ScriptedTranslator::new()
            };
            let mut source = serde_json::Map::new();
            for i in 0..(BATCH_SIZE + 5) {
                source.insert(format!("key{i:03}"), Value::String(format!("Text {i}")));
            }
            let (_dir, source_path, target_path) =
                files(&serde_json::to_string(&source).unwrap(), None);

            let (outcome, error) = job(&machine, false)
                .translate_file(&source_path, &target_path)
                .await
                .unwrap();
            assert!(error.is_some());
            assert_eq!(outcome.translated, BATCH_SIZE);
            assert_eq!(read(&target_path).as_object().unwrap().len(), BATCH_SIZE);
        }
    }
}

fn collect_locale_keys(root: &Path, locale: &str) -> laravel::Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();

    let flat_file = root.join(format!("{locale}.json"));
    if flat_file.is_file() {
        let map: Map<String, Value> = serde_json::from_str(&fs::read_to_string(&flat_file)?)?;
        for (k, v) in map {
            if v.is_string() {
                keys.insert(k);
            }
        }
    }

    let group_dir = root.join(locale);
    if group_dir.is_dir() {
        for entry in fs::read_dir(&group_dir)? {
            let path = entry?.path();
            if path.extension().and_then(OsStr::to_str) != Some("json") {
                continue;
            }
            if let Some(group) = path.file_stem().and_then(OsStr::to_str) {
                let map: Map<String, Value> = serde_json::from_str(&fs::read_to_string(&path)?)?;
                flatten_keys(group, &map, &mut keys);
            }
        }
    }

    Ok(keys)
}

fn flatten_keys(prefix: &str, map: &Map<String, Value>, out: &mut BTreeSet<String>) {
    for (key, value) in map {
        let full = format!("{prefix}.{key}");
        match value {
            Value::Object(child) => flatten_keys(&full, child, out),
            Value::String(_) => {
                out.insert(full);
            }
            _ => {}
        }
    }
}
