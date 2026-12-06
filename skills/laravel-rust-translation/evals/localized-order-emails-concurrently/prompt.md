---
tags: [skill-creator]
max_turns: 30
timeout_seconds: 900
allowed_tools: [Read, Glob, Grep, Skill, Write, Edit, Bash]
---

In our Laravel for Rust shop (we use laravel-rust-translation for i18n) I need a function that, after a product goes back in stock, sends a 'back in stock' email to every subscriber in their own language. Users have an optional locale column. There can be thousands of subscribers so send them concurrently, and the subject + body come from lang/{locale}/mail.json. Write the Rust code (model trait impl + the notify function) and the en/de/fr lang entries into the current directory.
