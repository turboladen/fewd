//! Create the prep session and prep task tables.
//!
//! A prep session is a dated, ordered list of cooking tasks done ahead of
//! several meals. `prep_tasks.meal_ids` and `prep_tasks.person_ids` hold JSON
//! arrays of ids in TEXT columns. No foreign key is declared on
//! `prep_tasks.session_id`; the service deletes a session's tasks itself.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(PrepSessions::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PrepSessions::Id)
                            .string()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(PrepSessions::Date).date().not_null())
                    .col(ColumnDef::new(PrepSessions::Title).string().not_null())
                    .col(ColumnDef::new(PrepSessions::Notes).text().null())
                    .col(
                        ColumnDef::new(PrepSessions::SkippedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(PrepSessions::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PrepSessions::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(PrepTasks::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PrepTasks::Id)
                            .string()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(PrepTasks::SessionId).string().not_null())
                    .col(ColumnDef::new(PrepTasks::OrderIndex).integer().not_null())
                    .col(ColumnDef::new(PrepTasks::Text).text().not_null())
                    .col(ColumnDef::new(PrepTasks::DurationMinutes).integer().null())
                    .col(ColumnDef::new(PrepTasks::RecipeId).string().null())
                    .col(ColumnDef::new(PrepTasks::MealIds).text().not_null())
                    .col(ColumnDef::new(PrepTasks::PersonIds).text().not_null())
                    .col(
                        ColumnDef::new(PrepTasks::CompletedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_prep_tasks_session_id")
                    .table(PrepTasks::Table)
                    .col(PrepTasks::SessionId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(PrepTasks::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(PrepSessions::Table).to_owned())
            .await
    }
}

#[derive(Iden)]
enum PrepSessions {
    Table,
    Id,
    Date,
    Title,
    Notes,
    SkippedAt,
    CreatedAt,
    UpdatedAt,
}

#[derive(Iden)]
enum PrepTasks {
    Table,
    Id,
    SessionId,
    OrderIndex,
    Text,
    DurationMinutes,
    RecipeId,
    MealIds,
    PersonIds,
    CompletedAt,
}
