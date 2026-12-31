//! Add optional make-ahead facts to recipes.
//!
//! All three columns are nullable, so existing rows are unaffected and a
//! recipe without make-ahead facts simply has none. `keeps_days` is its own
//! integer column because searches filter on it in SQL. Range checks live in
//! the service layer, not in the schema.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Recipes::Table)
                    .add_column(ColumnDef::new(Recipes::KeepsDays).integer().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Recipes::Table)
                    .add_column(ColumnDef::new(Recipes::FreezerFriendly).boolean().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Recipes::Table)
                    .add_column(ColumnDef::new(Recipes::MakeAheadNotes).text().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for column in [
            Recipes::MakeAheadNotes,
            Recipes::FreezerFriendly,
            Recipes::KeepsDays,
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(Recipes::Table)
                        .drop_column(column)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }
}

#[derive(Iden, Clone, Copy)]
enum Recipes {
    Table,
    KeepsDays,
    FreezerFriendly,
    MakeAheadNotes,
}
