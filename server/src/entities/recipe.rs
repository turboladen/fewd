use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "recipes")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub source: String,
    #[sea_orm(column_type = "Text")]
    pub source_url: Option<String>,
    pub parent_recipe_id: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub prep_time: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub cook_time: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub total_time: Option<String>,
    /// `total_time` normalized to whole minutes (NULL when absent or the unit
    /// isn't recognized). Backfilled by m20260607; populated on create/update
    /// via `migration::total_minutes`. `search_recipes`' time filter compares
    /// this column so hour-authored recipes match correctly.
    pub total_minutes: Option<i32>,
    pub servings: i32,
    #[sea_orm(column_type = "Text")]
    pub portion_size: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub instructions: String,
    #[sea_orm(column_type = "Text")]
    pub ingredients: String,
    #[sea_orm(column_type = "Text")]
    pub nutrition_per_serving: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub tags: String,
    pub notes: Option<String>,
    pub icon: Option<String>,
    /// Whole days the cooked dish keeps in the fridge, 0 to 365.
    pub keeps_days: Option<i32>,
    /// Whether the dish freezes well; `None` means unknown.
    pub freezer_friendly: Option<bool>,
    #[sea_orm(column_type = "Text")]
    pub make_ahead_notes: Option<String>,
    pub is_favorite: bool,
    pub times_planned: i32,
    pub last_planned: Option<DateTimeUtc>,
    pub rating: Option<f64>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
