use laravel::config::Env;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_rust_saved_filter::{Owner, SavedFilter, SavedFilterServiceProvider, export};
use serde_json::json;

fn app() -> Application {
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_ENV", "testing".to_owned()),
            ("DB_CONNECTION", "primary".to_owned()),
            ("DATABASE_URL", "sqlite::memory:".to_owned()),
        ]))
        .with_providers(|providers| {
            providers.add(SavedFilterServiceProvider);
        })
        .refresh_database()
        .create()
}

fn names(filters: &[SavedFilter]) -> Vec<&str> {
    filters.iter().map(|f| f.name.as_str()).collect()
}

#[tokio::test]
async fn visibility_and_one_default_per_owner() -> laravel::Result<()> {
    app()
        .scope(async || {
            let ada = Owner::new("users", 1);
            let bob = Owner::new("users", 2);
            create!(SavedFilter {
                resource: "posts".to_owned(),
                name: "Preset".to_owned(),
                order_column: 1,
                is_default: true
            })
            .await?;
            create!(SavedFilter {
                owner_type: Some(ada.kind.clone()),
                owner_id: Some(ada.id.clone()),
                resource: "posts".to_owned(),
                name: "Mine".to_owned(),
                filters: Some(laravel::db::Json(json!({"status": {"value": "draft"}}))),
                is_default: true,
            })
            .await?;
            let mut shared = create!(SavedFilter {
                owner_type: Some(bob.kind.clone()),
                owner_id: Some(bob.id.clone()),
                resource: "posts".to_owned(),
                name: "Shared".to_owned(),
                is_public: true,
                is_default: true,
            })
            .await?;
            create!(SavedFilter {
                owner_type: Some("users".to_owned()),
                owner_id: Some("2".to_owned()),
                resource: "posts".to_owned(),
                name: "Private".to_owned()
            })
            .await?;
            create!(SavedFilter {
                resource: "posts".to_owned(),
                name: "Other tenant".to_owned(),
                tenant_id: Some("9".to_owned())
            })
            .await?;

            let ada_sees = SavedFilter::for_table("posts", None, Some(&ada))
                .get()
                .await?;
            assert_eq!(names(&ada_sees), ["Mine", "Shared", "Preset"]);
            let guest_sees = SavedFilter::for_table("posts", None, None).get().await?;
            assert_eq!(names(&guest_sees), ["Shared", "Preset"]);
            assert!(!ada_sees[1].is_owned_by(Some(&ada)) && ada_sees[1].is_visible_to(Some(&ada)));

            let default = SavedFilter::default_for("posts", None, Some(&ada)).await?;
            assert_eq!(default.map(|f| f.name).as_deref(), Some("Mine"));
            let default = SavedFilter::default_for("posts", None, None).await?;
            assert_eq!(default.map(|f| f.name).as_deref(), Some("Preset"));

            // Bob marks another filter: his previous default is unmarked, Ada's stays.
            let mut private = SavedFilter::query()
                .filter(SavedFilter::name.eq("Private"))
                .first()
                .await?
                .expect("created");
            private.make_default().await?;
            shared = SavedFilter::find(shared.id).await?.expect("still there");
            assert!(!shared.is_default);
            let defaults = SavedFilter::query()
                .filter(SavedFilter::is_default.eq(true))
                .count()
                .await?;
            assert_eq!(defaults, 3, "preset, Ada's and Bob's new one");

            assert_eq!(SavedFilter::delete_owned_by(&bob).await?, 2);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn export_and_import_presets() -> laravel::Result<()> {
    app()
        .scope(async || {
            create!(SavedFilter {
                resource: "posts".to_owned(),
                name: "Drafts".to_owned(),
                filters: Some(laravel::db::Json(json!({"status": {"value": "draft"}}))),
                column_order: Some(laravel::db::Json(vec![
                    "title".to_owned(),
                    "status".to_owned()
                ])),
                sort_column: Some("created_at".to_owned()),
            })
            .await?;
            create!(SavedFilter {
                owner_id: Some("1".to_owned()),
                owner_type: Some("users".to_owned()),
                resource: "posts".to_owned(),
                name: "Not a preset".to_owned()
            })
            .await?;

            let payload = export(None, &[]).await?;
            let rows = payload["saved_filters"].as_array().expect("list");
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["column_order"], json!(["title", "status"]));

            // Into a tenant, locked; a partial row updates only its own keys.
            let imported = SavedFilter::import(&payload, None, Some("7"), Some(true)).await?;
            assert_eq!(imported.len(), 1);
            assert!(imported[0].is_locked);
            let update = json!([
                {"resource": "posts", "name": "Drafts", "search": "rust"},
                {"resource": "posts", "name": " "},
                {"name": "no resource"},
                {"resource": "posts", "name": "Bad", "is_public": "yes"}
            ]);
            let imported = SavedFilter::import(&update, None, Some("7"), None).await?;
            assert_eq!(imported.len(), 1);
            let drafts = &imported[0];
            assert_eq!(drafts.search.as_deref(), Some("rust"));
            assert_eq!(drafts.sort_column.as_deref(), Some("created_at"), "kept");
            assert!(drafts.is_locked, "kept");
            assert_eq!(SavedFilter::query().count().await?, 3);
            Ok(())
        })
        .await
}
