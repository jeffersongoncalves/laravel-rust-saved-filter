![Laravel Rust Saved Filter](banners/laravel-rust-saved-filter.png)

# Laravel Rust Saved Filter

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-saved-filter?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-saved-filter/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-saved-filter/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-saved-filter/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-saved-filter?style=flat-square)](LICENSE.md)

Saved table views for [Laravel for Rust](https://laravel.com/rust). A view stores:

- filters, sort, search and column searches
- visible columns and column order
- page size and grouping

Views are saved per owner, tenant and table. Presets (no owner) are shared with everyone, and each owner has one default view per table.

Rust port of [jeffersongoncalves/laravel-saved-filter](https://github.com/jeffersongoncalves/laravel-saved-filter).

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

## How it differs from the PHP package

- The PHP package plugs into Filament tables. Laravel for Rust has no table UI yet, so this crate is the storage and the rules. Your UI (Inertia, HTMX, a JSON API) reads and writes `SavedFilter` rows.
- An owner is an `Owner { kind, id }` pair (`Owner::new("users", user.id)`), not a morph relation. Orphan pruning can't look up foreign models, so call `SavedFilter::delete_owned_by(&owner)` when an owner is deleted.
- Scheduled email reports are not ported: they need a report builder and mail from the app.

## Installation

```toml
[dependencies]
laravel-rust-saved-filter = { git = "https://github.com/jeffersongoncalves/laravel-rust-saved-filter" }
```

```rust
use laravel_rust_saved_filter::SavedFilterServiceProvider;

.with_providers(|providers| {
    providers.add(SavedFilterServiceProvider);
})
```

The provider registers the `saved_filters` migration and three commands.

## Usage

```rust
use laravel::model::create;
use laravel_rust_saved_filter::{Owner, SavedFilter};

let owner = Owner::new("users", user.id);

// Presets, public views and the owner's own, in display order.
let views = SavedFilter::for_table("posts", None, Some(&owner)).get().await?;

// The view the table opens with: the owner's default, else a preset default.
let default = SavedFilter::default_for("posts", None, Some(&owner)).await?;

let mut view = create!(SavedFilter {
    owner_type: Some(owner.kind.clone()),
    owner_id: Some(owner.id.clone()),
    resource: "posts".to_owned(),
    name: "My drafts".to_owned(),
    filters: Some(laravel::db::Json(serde_json::json!({"status": {"value": "draft"}}))),
})
.await?;
view.make_default().await?; // unmarks the owner's previous default for "posts"
```

More on `SavedFilter`:

- `is_preset()`, `is_owned_by(owner)` and `is_visible_to(owner)`
- `portable()`
- `import(payload, owner, tenant, locked)`

`for_table` returns a query builder, so you can add filters before `get()`. `is_locked` is stored for your UI to enforce.

## Commands

| Command | What it does |
|---|---|
| `saved-filter:export [path] [--tenant=] [--resource=...]` | Writes the presets as `{"saved_filters": [...]}` |
| `saved-filter:import <path> [--tenant=] [--locked=true\|false]` | Creates or updates presets, matched by resource + name |
| `saved-filter:prune --resource=... [--dry-run]` | Deletes the views of removed tables |

Import skips rows without a resource or a name, and rows with fields of the wrong type. Keys missing from a row keep their current value.

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
