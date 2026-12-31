use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "prep_tasks")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub session_id: String,
    pub order_index: i32,
    #[sea_orm(column_type = "Text")]
    pub text: String,
    pub duration_minutes: Option<i32>,
    pub recipe_id: Option<String>,
    /// JSON array of meal ids.
    #[sea_orm(column_type = "Text")]
    pub meal_ids: String,
    /// JSON array of person ids.
    #[sea_orm(column_type = "Text")]
    pub person_ids: String,
    pub completed_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
