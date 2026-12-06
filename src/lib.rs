//! Saved table views for Laravel for Rust: filters, sort, search, visible columns, column order,
//! page size and grouping, saved per owner, tenant and table.
//!
//! The PHP package plugs into Filament tables. Laravel for Rust has no table UI, so this crate is
//! the storage and the rules: whatever renders the table (Inertia, HTMX, a JSON API) reads and
//! writes [`SavedFilter`] rows. An owner is any `(kind, id)` pair ([`Owner`]); a filter without an
//! owner is a preset that everyone sees.

use std::collections::BTreeMap;
use std::path::PathBuf;

use laravel::console::clap;
use laravel::container::Registrar;
use laravel::db::{Builder, Condition, Json, any};
use laravel::foundation::ServiceProvider;
use laravel::model::{Changes, Draft, Hooks, create, model, update};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Who a filter belongs to: a kind (`users`, `admins`) and an id, stored as strings so int, UUID
/// and ULID keys all fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub kind: String,
    pub id: String,
}

impl Owner {
    #[must_use]
    pub fn new(kind: impl Into<String>, id: impl ToString) -> Self {
        Self {
            kind: kind.into(),
            id: id.to_string(),
        }
    }
}

/// A saved table state. `owner_id` null = preset, `tenant_id` null = no tenant.
#[model(hooks)]
pub struct SavedFilter {
    pub id: i64,
    pub owner_type: Option<String>,
    pub owner_id: Option<String>,
    pub tenant_id: Option<String>,
    /// The table key, such as `posts` or `admin.users`.
    pub resource: String,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// Filter state, keyed by filter name.
    pub filters: Option<Json<Value>>,
    pub sort_column: Option<String>,
    /// `asc` or `desc`.
    pub sort_direction: Option<String>,
    /// Column name => visible.
    pub toggled_columns: Option<Json<BTreeMap<String, bool>>>,
    /// The columns in display order; null = the table's own order.
    pub column_order: Option<Json<Vec<String>>>,
    pub search: Option<String>,
    /// Column name => search.
    pub column_searches: Option<Json<Value>>,
    /// A page size option (`"25"`, `"all"`); null = the table's default.
    pub records_per_page: Option<String>,
    pub grouping: Option<String>,
    pub grouping_direction: Option<String>,
    #[default]
    pub is_default: bool,
    #[default]
    pub is_public: bool,
    #[default]
    pub is_locked: bool,
    #[default]
    pub order_column: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The fields that describe a filter on its own: what export writes and import reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Portable {
    pub resource: String,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub filters: Option<Value>,
    pub sort_column: Option<String>,
    pub sort_direction: Option<String>,
    pub toggled_columns: Option<BTreeMap<String, bool>>,
    pub column_order: Option<Vec<String>>,
    pub search: Option<String>,
    pub column_searches: Option<Value>,
    pub records_per_page: Option<String>,
    pub grouping: Option<String>,
    pub grouping_direction: Option<String>,
    pub is_default: bool,
    pub is_public: bool,
    pub is_locked: bool,
    pub order_column: i64,
}

/// One default per owner, tenant and table: unmark the others (all but `except`).
async fn unmark_defaults(
    except: Option<i64>,
    resource: String,
    tenant_id: Option<String>,
    owner_type: Option<String>,
    owner_id: Option<String>,
) -> laravel::Result<()> {
    let mut query = SavedFilter::query().filter(
        SavedFilter::is_default.eq(true)
            & SavedFilter::resource.eq(resource)
            & SavedFilter::tenant_id.eq(tenant_id)
            & SavedFilter::owner_type.eq(owner_type)
            & SavedFilter::owner_id.eq(owner_id),
    );
    if let Some(id) = except {
        query = query.filter(SavedFilter::id.ne(id));
    }
    query.update().is_default(false).await?;
    Ok(())
}

impl Hooks for SavedFilter {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        if draft.get(Self::is_default) == Some(&true) {
            unmark_defaults(
                None,
                draft.get(Self::resource).cloned().unwrap_or_default(),
                draft.get(Self::tenant_id).cloned().flatten(),
                draft.get(Self::owner_type).cloned().flatten(),
                draft.get(Self::owner_id).cloned().flatten(),
            )
            .await?;
        }
        Ok(())
    }

    async fn updating(&mut self, _changes: &Changes<Self>) -> laravel::Result<()> {
        if self.is_default {
            unmark_defaults(
                Some(self.id),
                self.resource.clone(),
                self.tenant_id.clone(),
                self.owner_type.clone(),
                self.owner_id.clone(),
            )
            .await?;
        }
        Ok(())
    }
}

fn owned_by(owner: Option<&Owner>) -> Condition {
    match owner {
        Some(owner) => {
            SavedFilter::owner_type.eq(Some(owner.kind.clone()))
                & SavedFilter::owner_id.eq(Some(owner.id.clone()))
        }
        None => SavedFilter::owner_id.is_null(),
    }
}

impl SavedFilter {
    /// The filters `owner` sees on a table, in display order: presets, public filters and the
    /// owner's own. `None` = presets and public filters only.
    pub fn for_table(resource: &str, tenant: Option<&str>, owner: Option<&Owner>) -> Builder<Self> {
        let mut visible = vec![Self::owner_id.is_null(), Self::is_public.eq(true)];
        if owner.is_some() {
            visible.push(owned_by(owner));
        }
        Self::query()
            .filter(Self::resource.eq(resource.to_owned()))
            .filter(Self::tenant_id.eq(tenant.map(str::to_owned)))
            .filter(any(visible))
            .order_by(Self::order_column.asc())
            .order_by(Self::id.asc())
    }

    /// The filter a table opens with for `owner`: their own default, else a preset default.
    ///
    /// # Errors
    ///
    /// When the query fails.
    pub async fn default_for(
        resource: &str,
        tenant: Option<&str>,
        owner: Option<&Owner>,
    ) -> laravel::Result<Option<Self>> {
        let defaults: Vec<Self> = Self::for_table(resource, tenant, owner)
            .filter(Self::is_default.eq(true))
            .get()
            .await?;
        let own = defaults.iter().position(|filter| filter.is_owned_by(owner));
        let preset = defaults.iter().position(Self::is_preset);
        Ok(own
            .or(preset)
            .and_then(|index| defaults.into_iter().nth(index)))
    }

    #[must_use]
    pub fn is_preset(&self) -> bool {
        self.owner_id.is_none()
    }

    #[must_use]
    pub fn is_owned_by(&self, owner: Option<&Owner>) -> bool {
        owner.is_some_and(|owner| {
            self.owner_type.as_deref() == Some(owner.kind.as_str())
                && self.owner_id.as_deref() == Some(owner.id.as_str())
        })
    }

    /// Presets, public filters and the owner's own.
    #[must_use]
    pub fn is_visible_to(&self, owner: Option<&Owner>) -> bool {
        self.is_preset() || self.is_public || self.is_owned_by(owner)
    }

    /// Mark as the owner's default for this table (unmarks the previous one).
    ///
    /// # Errors
    ///
    /// When the update fails.
    pub async fn make_default(&mut self) -> laravel::Result<()> {
        let this = &mut *self;
        update!(this { is_default: true }).await?;
        Ok(())
    }

    /// Delete every filter of `owner`: call it when the owner is deleted.
    ///
    /// # Errors
    ///
    /// When the delete fails.
    pub async fn delete_owned_by(owner: &Owner) -> laravel::Result<u64> {
        Self::query().filter(owned_by(Some(owner))).delete().await
    }

    #[must_use]
    pub fn portable(&self) -> Portable {
        Portable {
            resource: self.resource.clone(),
            name: self.name.clone(),
            icon: self.icon.clone(),
            color: self.color.clone(),
            filters: self.filters.clone().map(|json| json.0),
            sort_column: self.sort_column.clone(),
            sort_direction: self.sort_direction.clone(),
            toggled_columns: self.toggled_columns.clone().map(|json| json.0),
            column_order: self.column_order.clone().map(|json| json.0),
            search: self.search.clone(),
            column_searches: self.column_searches.clone().map(|json| json.0),
            records_per_page: self.records_per_page.clone(),
            grouping: self.grouping.clone(),
            grouping_direction: self.grouping_direction.clone(),
            is_default: self.is_default,
            is_public: self.is_public,
            is_locked: self.is_locked,
            order_column: self.order_column,
        }
    }

    /// Create or update filters from exported rows, matched by resource + name for `owner` and
    /// `tenant`. Accepts `{"saved_filters": [...]}` or a plain list. Rows without a resource or a
    /// name, or with fields of the wrong type, are skipped. `locked` overrides `is_locked`.
    ///
    /// # Errors
    ///
    /// When a query fails.
    pub async fn import(
        payload: &Value,
        owner: Option<&Owner>,
        tenant: Option<&str>,
        locked: Option<bool>,
    ) -> laravel::Result<Vec<Self>> {
        let rows = payload.get("saved_filters").unwrap_or(payload);
        let mut imported = vec![];
        for row in rows.as_array().into_iter().flatten() {
            let Some(row) = row.as_object() else { continue };
            let (Some(resource), Some(name)) = (
                row.get("resource").and_then(Value::as_str),
                row.get("name").and_then(Value::as_str),
            ) else {
                continue;
            };
            if name.trim().is_empty() {
                continue;
            }

            let existing = Self::query()
                .filter(owned_by(owner))
                .filter(Self::tenant_id.eq(tenant.map(str::to_owned)))
                .filter(Self::resource.eq(resource.to_owned()) & Self::name.eq(name.to_owned()))
                .first()
                .await?;
            // Keys missing from the row keep their current value, like the PHP fill().
            let mut merged = match existing
                .as_ref()
                .map(|f| serde_json::to_value(f.portable()))
            {
                Some(Ok(Value::Object(current))) => current,
                _ => Map::new(),
            };
            merged.extend(row.iter().map(|(k, v)| (k.clone(), v.clone())));
            let Ok(mut fields) = serde_json::from_value::<Portable>(Value::Object(merged)) else {
                continue;
            };
            if let Some(locked) = locked {
                fields.is_locked = locked;
            }
            imported.push(save(existing, fields, owner, tenant).await?);
        }
        Ok(imported)
    }
}

async fn save(
    existing: Option<SavedFilter>,
    p: Portable,
    owner: Option<&Owner>,
    tenant: Option<&str>,
) -> laravel::Result<SavedFilter> {
    let (filters, toggled_columns, column_order, column_searches) = (
        p.filters.map(Json),
        p.toggled_columns.map(Json),
        p.column_order.map(Json),
        p.column_searches.map(Json),
    );
    let Some(mut filter) = existing else {
        return create!(SavedFilter {
            owner_type: owner.map(|o| o.kind.clone()),
            owner_id: owner.map(|o| o.id.clone()),
            tenant_id: tenant.map(str::to_owned),
            resource: p.resource,
            name: p.name,
            icon: p.icon,
            color: p.color,
            filters,
            sort_column: p.sort_column,
            sort_direction: p.sort_direction,
            toggled_columns,
            column_order,
            search: p.search,
            column_searches,
            records_per_page: p.records_per_page,
            grouping: p.grouping,
            grouping_direction: p.grouping_direction,
            is_default: p.is_default,
            is_public: p.is_public,
            is_locked: p.is_locked,
            order_column: p.order_column,
        })
        .await;
    };
    let this = &mut filter;
    update!(this {
        icon: p.icon,
        color: p.color,
        filters,
        sort_column: p.sort_column,
        sort_direction: p.sort_direction,
        toggled_columns,
        column_order,
        search: p.search,
        column_searches,
        records_per_page: p.records_per_page,
        grouping: p.grouping,
        grouping_direction: p.grouping_direction,
        is_default: p.is_default,
        is_public: p.is_public,
        is_locked: p.is_locked,
        order_column: p.order_column,
    })
    .await?;
    Ok(filter)
}

/// The presets of `tenant` (only `resources`, or all when empty) as
/// `{"saved_filters": [...]}`, ordered by resource then display order.
///
/// # Errors
///
/// When the query fails.
pub async fn export(tenant: Option<&str>, resources: &[String]) -> laravel::Result<Value> {
    let mut query = SavedFilter::query()
        .filter(SavedFilter::owner_id.is_null())
        .filter(SavedFilter::tenant_id.eq(tenant.map(str::to_owned)));
    if !resources.is_empty() {
        query = query.filter(SavedFilter::resource.is_in(resources.to_vec()));
    }
    let filters = query
        .order_by(SavedFilter::resource.asc())
        .order_by(SavedFilter::order_column.asc())
        .order_by(SavedFilter::id.asc())
        .get()
        .await?;
    let rows: Vec<Portable> = filters.iter().map(SavedFilter::portable).collect();
    Ok(json!({ "saved_filters": rows }))
}

/// `saved-filter:export [path] [--tenant=] [--resource=...]`.
#[derive(clap::Parser)]
#[command(
    name = "saved-filter:export",
    about = "Export the preset saved filters as JSON"
)]
pub struct ExportCommand {
    /// Write to this file instead of the console.
    path: Option<PathBuf>,
    /// Only this tenant's presets (default: no tenant).
    #[arg(long)]
    tenant: Option<String>,
    /// Only these tables.
    #[arg(long)]
    resource: Vec<String>,
}

#[laravel::console::command]
impl ExportCommand {
    async fn handle(self) -> laravel::Result<()> {
        let payload = export(self.tenant.as_deref(), &self.resource).await?;
        let json = serde_json::to_string_pretty(&payload).map_err(laravel::Error::from)?;
        match self.path {
            None => println!("{json}"),
            Some(path) => {
                std::fs::write(&path, json + "\n").map_err(laravel::Error::from)?;
                println!("Exported to {}.", path.display());
            }
        }
        Ok(())
    }
}

/// `saved-filter:import <path> [--tenant=] [--locked=true|false]`.
#[derive(clap::Parser)]
#[command(
    name = "saved-filter:import",
    about = "Import preset saved filters from JSON"
)]
pub struct ImportCommand {
    path: PathBuf,
    /// Import for this tenant (default: no tenant).
    #[arg(long)]
    tenant: Option<String>,
    /// Override `is_locked` on every imported filter.
    #[arg(long)]
    locked: Option<bool>,
}

#[laravel::console::command]
impl ImportCommand {
    async fn handle(self) -> laravel::Result<()> {
        let payload: Value = std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .ok_or_else(|| {
                laravel::Error::msg(format!(
                    "{} is not a readable JSON file.",
                    self.path.display()
                ))
            })?;
        let imported =
            SavedFilter::import(&payload, None, self.tenant.as_deref(), self.locked).await?;
        println!("Imported {} preset(s).", imported.len());
        Ok(())
    }
}

/// `saved-filter:prune --resource=... [--dry-run]`.
#[derive(clap::Parser)]
#[command(
    name = "saved-filter:prune",
    about = "Delete the saved filters of tables that no longer exist"
)]
pub struct PruneCommand {
    /// The removed tables.
    #[arg(long, required = true)]
    resource: Vec<String>,
    /// Count without deleting.
    #[arg(long)]
    dry_run: bool,
}

#[laravel::console::command]
impl PruneCommand {
    async fn handle(self) -> laravel::Result<()> {
        let query = SavedFilter::query().filter(SavedFilter::resource.is_in(self.resource));
        if self.dry_run {
            println!("{} saved filter(s) would be deleted.", query.count().await?);
        } else {
            println!("{} saved filter(s) deleted.", query.delete().await?);
        }
        Ok(())
    }
}

/// Registers the migration and the export, import and prune commands.
pub struct SavedFilterServiceProvider;

impl ServiceProvider for SavedFilterServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
        app.commands().add::<ExportCommand>();
        app.commands().add::<ImportCommand>();
        app.commands().add::<PruneCommand>();
    }
}

laravel::db::migrations!(fn migrations = "database/migrations");
