//! Add optional daily nutrition targets to people.
//!
//! All four columns are nullable integers, so existing rows are unaffected
//! and a person without targets simply has none. Range checks live in the
//! service layer, not in the schema.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const COLUMNS: [People; 4] = [
    People::CalorieTarget,
    People::ProteinTargetGrams,
    People::CarbsTargetGrams,
    People::FatTargetGrams,
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for column in COLUMNS {
            manager
                .alter_table(
                    Table::alter()
                        .table(People::Table)
                        .add_column(ColumnDef::new(column).integer().null())
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for column in COLUMNS.into_iter().rev() {
            manager
                .alter_table(
                    Table::alter()
                        .table(People::Table)
                        .drop_column(column)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }
}

#[derive(Iden, Clone, Copy)]
enum People {
    Table,
    CalorieTarget,
    ProteinTargetGrams,
    CarbsTargetGrams,
    FatTargetGrams,
}
