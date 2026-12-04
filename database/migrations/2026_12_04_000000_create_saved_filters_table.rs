use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("saved_filters", |table| {
            table.id();
            // String keys: owners may use int, UUID or ULID ids. Null owner = preset.
            table.string("owner_type").nullable();
            table.string("owner_id").nullable();
            table.string("tenant_id").nullable();
            table.string("resource");
            table.string("name");
            table.string("icon").nullable();
            table.string("color").nullable();
            table.json("filters").nullable();
            table.string("sort_column").nullable();
            table.string("sort_direction").length(4).nullable();
            table.json("toggled_columns").nullable();
            table.json("column_order").nullable();
            table.string("search").nullable();
            table.json("column_searches").nullable();
            table.string("records_per_page").length(20).nullable();
            table.string("grouping").nullable();
            table.string("grouping_direction").length(4).nullable();
            table.boolean("is_default").default(false);
            table.boolean("is_public").default(false);
            table.boolean("is_locked").default(false);
            table.integer("order_column").default(0);
            table.timestamps();
            table.index(["resource", "tenant_id", "owner_id"]);
            table.index(["owner_type", "owner_id"]);
        })
        .await?;
    Ok(())
}
