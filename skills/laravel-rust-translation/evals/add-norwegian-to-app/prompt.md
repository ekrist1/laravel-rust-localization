---
tags: [skill-creator]
max_turns: 30
timeout_seconds: 900
allowed_tools: [Read, Glob, Grep, Skill, Write, Edit, Bash]
---

I've got a Laravel for Rust app (the laravel crate) and want to make it bilingual English/Norwegian (nb) using the laravel-rust-translation crate. Please write the pieces I need into the current directory: the Cargo.toml dependency line, the provider registration in src/app.rs, the lang files, a welcome handler that greets the logged-in user by name and says how many unread messages they have, a PUT /locale handler so users can switch language from a dropdown, and the .env lines. Our mobile app hits the /api routes and also sends Accept-Language, so those responses need to be translated too.
