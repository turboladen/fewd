use sea_orm::*;

use crate::dto::PersonServingDto;
use crate::dto::{CreateMealTemplateDto, UpdateMealTemplateDto};
use crate::entities::meal::Entity as Meal;
use crate::entities::meal_template::{self, Entity as MealTemplate};
use crate::services::normalize::{required_name, trim_adhoc_item_names};
use crate::services::service_error::{check_servings_counts, ServiceError, ValidationError};
use crate::services::to_json;

pub struct MealTemplateService;

impl MealTemplateService {
    pub async fn get_all(db: &DatabaseConnection) -> Result<Vec<meal_template::Model>, DbErr> {
        MealTemplate::find()
            .order_by_asc(meal_template::Column::MealType)
            .order_by_asc(meal_template::Column::Name)
            .all(db)
            .await
    }

    pub async fn get_by_id(
        db: &DatabaseConnection,
        id: String,
    ) -> Result<Option<meal_template::Model>, DbErr> {
        MealTemplate::find_by_id(id).one(db).await
    }

    pub async fn create(
        db: &DatabaseConnection,
        mut data: CreateMealTemplateDto,
    ) -> Result<meal_template::Model, ServiceError> {
        let name = required_name("name", data.name)?;
        check_servings_counts(&data.servings)?;
        trim_adhoc_item_names(&mut data.servings)?;
        let now = chrono::Utc::now();

        let template = meal_template::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            name: Set(name),
            meal_type: Set(data.meal_type),
            servings: Set(to_json(&data.servings)?),
            created_at: Set(now),
            updated_at: Set(now),
        };

        Ok(template.insert(db).await?)
    }

    pub async fn update(
        db: &DatabaseConnection,
        id: String,
        mut data: UpdateMealTemplateDto,
    ) -> Result<meal_template::Model, ServiceError> {
        let name = data.name.map(|n| required_name("name", n)).transpose()?;
        if let Some(servings) = &mut data.servings {
            check_servings_counts(servings)?;
            trim_adhoc_item_names(servings)?;
        }
        let existing = MealTemplate::find_by_id(id)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("Meal template not found".to_string()))?;

        let mut template: meal_template::ActiveModel = existing.into();

        if let Some(name) = name {
            template.name = Set(name);
        }
        if let Some(meal_type) = data.meal_type {
            template.meal_type = Set(meal_type);
        }
        if let Some(ref servings) = data.servings {
            template.servings = Set(to_json(servings)?);
        }

        template.updated_at = Set(chrono::Utc::now());

        Ok(template.update(db).await?)
    }

    pub async fn delete(db: &DatabaseConnection, id: String) -> Result<(), DbErr> {
        MealTemplate::delete_by_id(id).exec(db).await?;
        Ok(())
    }

    /// Create a template from an existing meal
    pub async fn create_from_meal(
        db: &DatabaseConnection,
        meal_id: String,
        name: String,
    ) -> Result<meal_template::Model, ServiceError> {
        let name = required_name("name", name)?;
        let meal = Meal::find_by_id(meal_id)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("Meal not found".to_string()))?;

        // Parse servings from the meal to validate the JSON, then re-serialize
        let mut servings: Vec<PersonServingDto> = serde_json::from_str(&meal.servings)
            .map_err(|e| DbErr::Custom(format!("Failed to parse meal servings: {}", e)))?;
        // A stored meal can hold a count that meal writes reject, and a
        // template carrying it could not be applied.
        if let Err(ValidationError::NonPositiveServingsCount(count)) =
            check_servings_counts(&servings)
        {
            return Err(ValidationError::StoredServingsCount {
                meal_id: meal.id,
                count,
            }
            .into());
        }
        trim_adhoc_item_names(&mut servings)?;
        // A day-of note describes one day's prep, so a reusable template
        // does not carry it.
        for serving in &mut servings {
            if let PersonServingDto::Recipe { day_of_note, .. } = serving {
                *day_of_note = None;
            }
        }

        let now = chrono::Utc::now();
        let template = meal_template::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            name: Set(name),
            meal_type: Set(meal.meal_type),
            servings: Set(to_json(&servings)?),
            created_at: Set(now),
            updated_at: Set(now),
        };

        Ok(template.insert(db).await?)
    }
}
