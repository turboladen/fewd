use chrono::NaiveDate;
use sea_orm::*;

use crate::entities::person::{self, Entity as Person};
use crate::services::{begin_write, to_json};

/// Inserts the default family when the people table is empty. A database
/// that already has people is left alone without taking the write lock.
pub async fn seed_if_empty(db: &DatabaseConnection) -> Result<(), DbErr> {
    if Person::find().count(db).await? > 0 {
        return Ok(());
    }
    // A partial seed would leave the table non-empty and block every later
    // seed, so the recount and the people commit together or not at all.
    let txn = begin_write(db).await?;
    if Person::find().count(&txn).await? > 0 {
        return Ok(());
    }

    let now = chrono::Utc::now();
    let empty_json = to_json(&Vec::<String>::new())?;

    let people = vec![
        ("Alex", "1985-06-15"),
        ("Jordan", "1987-09-22"),
        ("Sam", "2014-03-08"),
        ("Pat", "2019-11-14"),
    ];

    for (name, birthdate) in people {
        let date = NaiveDate::parse_from_str(birthdate, "%Y-%m-%d")
            .map_err(|e| DbErr::Custom(format!("Invalid seed birthdate: {}", e)))?;

        let person = person::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            name: Set(name.to_string()),
            birthdate: Set(date),
            dietary_goals: Set(None),
            dislikes: Set(empty_json.clone()),
            favorites: Set(empty_json.clone()),
            notes: Set(None),
            drink_preferences: Set(None),
            drink_dislikes: Set(None),
            calorie_target: Set(None),
            protein_target_grams: Set(None),
            carbs_target_grams: Set(None),
            fat_target_grams: Set(None),
            is_active: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
            mcp_token_hash: Set(None),
            mcp_token_fingerprint: Set(None),
        };

        person.insert(&txn).await?;
    }
    txn.commit().await?;

    Ok(())
}
