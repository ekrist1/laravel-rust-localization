# Inertia frontend: `useLang`

Read this when building React (or Vue/Svelte) pages that display translations shared by `laravel_rust_translation::inertia::shared()`.

## Backend

```rust
// src/http/middleware/handle_inertia_requests.rs
use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        let i18n = laravel_rust_translation::inertia::shared().await?;

        Ok(props! {
            locale => i18n.locale,
            translations => i18n.translations,
        })
    }
}
```

`SetLocale` runs before `HandleInertiaRequests` in the `web` group, so `i18n.locale` is already the negotiated locale.

The shape of `translations`:

```json
{
  "I love programming.": "Me encanta programar.",          // from lang/es.json
  "messages": { "welcome": "¡Bienvenido, :name!" },        // from lang/es/messages.json
  "billing::messages": { "paid": "Pagado :amount" },       // directory-backed package namespace
  "billing::Invoice": "Factura"                            // namespace flat JSON
}
```

Fallback-locale strings fill any gaps.

## Frontend hook (React + TypeScript)

The hook below matches the Rust rules: a direct key lookup first, then a dot-path walk; placeholders replaced in a single pass, longest names first, with case-adapted values.

```tsx
// resources/js/hooks/use-lang.ts
import { usePage } from '@inertiajs/react';

type Dict = Record<string, unknown>;

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const capitalize = (value: string) => value.charAt(0).toUpperCase() + value.slice(1);

function replacePlaceholders(line: string, replace: Record<string, string | number>): string {
    const variants = new Map<string, string>();
    for (const [name, raw] of Object.entries(replace)) {
        if (!name) continue;
        const value = String(raw);
        variants.set(capitalize(name), capitalize(value));
        variants.set(name.toUpperCase(), value.toUpperCase());
        variants.set(name, value); // The exact name wins, as in Laravel.
    }
    if (variants.size === 0) return line;

    const names = [...variants.keys()].sort((a, b) => b.length - a.length).map(escapeRegExp);
    return line.replace(new RegExp(`:(${names.join('|')})`, 'g'), (match, name: string) => variants.get(name) ?? match);
}

export function useLang() {
    const { locale, translations } = usePage<{ locale: string; translations: Dict }>().props;

    function __(key: string, replace: Record<string, string | number> = {}): string {
        const line = typeof translations[key] === 'string'
            ? translations[key]
            : key.split('.').reduce<unknown>((acc, part) => (
                acc && typeof acc === 'object' ? (acc as Dict)[part] : undefined
            ), translations);

        return replacePlaceholders(typeof line === 'string' ? line : key, replace);
    }

    return { locale, __ };
}
```

Usage: `const { __ } = useLang(); __('messages.welcome', { name: user.name })`.

Pitfalls to avoid in hand-written variants:
- Chained `replaceAll(':name')` calls corrupt `:name_full`, because `:name` matches its prefix. Replace in a single pass, longest names first.
- The hook doesn't pluralize. For counts, either add the selector logic (`{n}` / `[a,b]` segments, then plural rules), or send already-pluralized strings from Rust with `tc!`.
- Switching language needs a server round-trip (for example, a `PUT /locale` that writes the session, then `router.reload()`), because the dictionary comes from the server.
