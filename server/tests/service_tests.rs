use fewd_lib::dto::{
    CreateMealDto, CreateMealTemplateDto, CreatePersonDto, CreateRecipeDto, IngredientAmountDto,
    IngredientDto, MealType, PersonServingDto, ShoppingListSplitDto, TimeValueDto, UpdateRecipeDto,
};
use fewd_lib::services::meal_service::MealService;
use fewd_lib::services::meal_template_service::MealTemplateService;
use fewd_lib::services::nutrition_summary_service::{
    NutritionSummaryService, NutritionTotals, UncountedReason, UncountedServing, UnreadableMeal,
};
use fewd_lib::services::person_service::PersonService;
use fewd_lib::services::prompt_builder::PromptBuilder;
use fewd_lib::services::recipe_adapter::{PersonAdaptOptions, RecipeAdapter};
use fewd_lib::services::recipe_enhancer;
use fewd_lib::services::recipe_scaler;
use fewd_lib::services::recipe_service::{RecipeService, SearchFilters};
use fewd_lib::services::recipe_times::drop_unusable_import_times;
use fewd_lib::services::seed_data;
use fewd_lib::services::service_error::{ServiceError, ValidationError};
use fewd_lib::services::settings_service::SettingsService;
use fewd_lib::services::shopping_service::ShoppingService;
use fewd_lib::services::suggestion_service::SuggestionService;
use migration::MigratorTrait;
use sea_orm::{Database, DatabaseConnection, EntityTrait, IntoActiveModel, Set};

async fn setup_db() -> DatabaseConnection {
    let db = Database::connect("sqlite::memory:").await.unwrap();
    migration::Migrator::up(&db, None).await.unwrap();
    db
}

fn test_person_dto(name: &str) -> CreatePersonDto {
    CreatePersonDto {
        name: name.to_string(),
        birthdate: "2000-01-15".to_string(),
        dietary_goals: None,
        dislikes: vec!["olives".to_string()],
        favorites: vec!["pasta".to_string()],
        notes: None,
        drink_preferences: None,
        drink_dislikes: None,
        ..Default::default()
    }
}

fn test_recipe_dto(name: &str) -> CreateRecipeDto {
    CreateRecipeDto {
        name: name.to_string(),
        description: Some("A test recipe".to_string()),
        source: "manual".to_string(),
        source_url: None,
        parent_recipe_id: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: 4,
        portion_size: None,
        instructions: "Mix and cook".to_string(),
        ingredients: vec![
            IngredientDto {
                name: "flour".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 2.0 },
                unit: "cups".to_string(),
                notes: None,
                or_alternative: None,
            },
            IngredientDto {
                name: "eggs".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 3.0 },
                unit: "whole".to_string(),
                notes: None,
                or_alternative: None,
            },
        ],
        nutrition_per_serving: None,
        tags: vec!["dinner".to_string(), "easy".to_string()],
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
    }
}

// --- PersonService Tests ---

#[tokio::test]
async fn person_create_and_get_all() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    assert_eq!(person.name, "Alice");
    assert!(person.is_active);
    assert_eq!(person.birthdate.to_string(), "2000-01-15");

    let all = PersonService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Alice");
}

#[tokio::test]
async fn person_get_all_filters_inactive() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();

    // Deactivate via update
    let update = fewd_lib::dto::UpdatePersonDto {
        name: None,
        birthdate: None,
        dietary_goals: None,
        dislikes: None,
        favorites: None,
        notes: None,
        is_active: Some(false),
        drink_preferences: None,
        drink_dislikes: None,
        ..Default::default()
    };
    PersonService::update(&db, person.id.clone(), update)
        .await
        .unwrap();

    let all = PersonService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 0);

    // But get_by_id still finds them
    let found = PersonService::get_by_id(&db, person.id).await.unwrap();
    assert!(found.is_some());
}

#[tokio::test]
async fn person_get_all_ordered_by_name() {
    let db = setup_db().await;
    PersonService::create(&db, test_person_dto("Zara"))
        .await
        .unwrap();
    PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    PersonService::create(&db, test_person_dto("Mia"))
        .await
        .unwrap();

    let all = PersonService::get_all(&db).await.unwrap();
    assert_eq!(all[0].name, "Alice");
    assert_eq!(all[1].name, "Mia");
    assert_eq!(all[2].name, "Zara");
}

#[tokio::test]
async fn person_update_partial_fields() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let update = fewd_lib::dto::UpdatePersonDto {
        name: Some("Alice Updated".to_string()),
        birthdate: None,
        dietary_goals: Some(Some("more protein".to_string())),
        dislikes: None,
        favorites: None,
        notes: None,
        is_active: None,
        drink_preferences: None,
        drink_dislikes: None,
        ..Default::default()
    };
    let updated = PersonService::update(&db, person.id, update).await.unwrap();
    assert_eq!(updated.name, "Alice Updated");
    assert_eq!(updated.dietary_goals, Some("more protein".to_string()));
    // Birthdate unchanged
    assert_eq!(updated.birthdate.to_string(), "2000-01-15");
}

#[tokio::test]
async fn person_invalid_birthdate_fails() {
    let db = setup_db().await;
    let dto = CreatePersonDto {
        name: "Test".to_string(),
        birthdate: "not-a-date".to_string(),
        dietary_goals: None,
        dislikes: vec![],
        favorites: vec![],
        notes: None,
        drink_preferences: None,
        drink_dislikes: None,
        ..Default::default()
    };
    let result = PersonService::create(&db, dto).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn person_delete() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    PersonService::delete(&db, person.id.clone()).await.unwrap();
    let found = PersonService::get_by_id(&db, person.id).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn person_find_active_by_name_is_case_insensitive() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    // Exact, lower-case, upper-case, and whitespace variants all match.
    for variant in ["Alice", "alice", "ALICE", "  Alice  "] {
        let found = PersonService::find_active_by_name(&db, variant)
            .await
            .unwrap();
        assert_eq!(
            found.as_ref().map(|p| p.id.as_str()),
            Some(alice.id.as_str()),
            "expected {variant:?} to match Alice's id"
        );
    }

    // Unknown name → None.
    let none = PersonService::find_active_by_name(&db, "Bob")
        .await
        .unwrap();
    assert!(none.is_none());

    // Empty or whitespace-only → None (no accidental first-match).
    assert!(PersonService::find_active_by_name(&db, "")
        .await
        .unwrap()
        .is_none());
    assert!(PersonService::find_active_by_name(&db, "   ")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn person_find_active_by_name_returns_none_on_normalized_duplicates() {
    // The schema doesn't enforce name uniqueness; if two active rows
    // normalize to the same name (e.g. "Alice" and "  ALICE  "), the
    // safe behavior is to fail closed (return None) rather than silently
    // pick one and authenticate as the wrong person.
    let db = setup_db().await;
    PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    PersonService::create(
        &db,
        CreatePersonDto {
            name: "  ALICE  ".to_string(),
            birthdate: "1990-01-01".to_string(),
            dietary_goals: None,
            dislikes: vec![],
            favorites: vec![],
            notes: None,
            drink_preferences: None,
            drink_dislikes: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let found = PersonService::find_active_by_name(&db, "alice")
        .await
        .unwrap();
    assert!(
        found.is_none(),
        "find_active_by_name must refuse to disambiguate when normalization collides"
    );
}

#[tokio::test]
async fn person_find_active_by_name_skips_inactive_rows() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    // Soft-delete (the delete() method removes the row; use the update path
    // to flip is_active instead, mirroring how the UI deactivates a person).
    PersonService::update(
        &db,
        alice.id.clone(),
        fewd_lib::dto::UpdatePersonDto {
            name: None,
            birthdate: None,
            dietary_goals: None,
            dislikes: None,
            favorites: None,
            notes: None,
            is_active: Some(false),
            drink_preferences: None,
            drink_dislikes: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let found = PersonService::find_active_by_name(&db, "Alice")
        .await
        .unwrap();
    assert!(
        found.is_none(),
        "deactivated Alice must not resolve as an active family member"
    );
}

#[tokio::test]
async fn person_json_fields_roundtrip() {
    let db = setup_db().await;
    let dto = CreatePersonDto {
        name: "Test".to_string(),
        birthdate: "2000-01-01".to_string(),
        dietary_goals: None,
        dislikes: vec!["olives".to_string(), "mushrooms".to_string()],
        favorites: vec!["pizza".to_string()],
        notes: None,
        drink_preferences: None,
        drink_dislikes: None,
        ..Default::default()
    };
    let person = PersonService::create(&db, dto).await.unwrap();

    let dislikes: Vec<String> = serde_json::from_str(&person.dislikes).unwrap();
    let favorites: Vec<String> = serde_json::from_str(&person.favorites).unwrap();
    assert_eq!(dislikes, vec!["olives", "mushrooms"]);
    assert_eq!(favorites, vec!["pizza"]);
}

// --- RecipeService Tests ---

#[tokio::test]
async fn recipe_tags_are_trimmed_on_create_and_update() {
    // `search_filtered` matches a tag against an already-trimmed needle, so
    // a padded tag that survived the write would render in the UI while
    // answering no tag search at all. Both write paths normalize.
    let db = setup_db().await;
    let recipe = RecipeService::create(
        &db,
        CreateRecipeDto {
            tags: vec![" Dinner ".to_string(), "  ".to_string(), "easy".to_string()],
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap();
    let created: Vec<String> = serde_json::from_str(&recipe.tags).unwrap();
    assert_eq!(created, vec!["Dinner", "easy"]);

    let updated = RecipeService::update(
        &db,
        recipe.id,
        UpdateRecipeDto {
            tags: Some(vec!["\tvegetarian\n".to_string(), String::new()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let rewritten: Vec<String> = serde_json::from_str(&updated.tags).unwrap();
    assert_eq!(rewritten, vec!["vegetarian"]);
}

#[tokio::test]
async fn recipe_clear_rating_sets_column_to_null() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let rated = RecipeService::update(
        &db,
        recipe.id.clone(),
        UpdateRecipeDto {
            rating: Some(Some(4.0)),
            is_favorite: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(rated.rating, Some(4.0));

    let cleared = RecipeService::clear_rating(&db, rated.clone())
        .await
        .unwrap();

    assert_eq!(cleared.rating, None);
    // Everything else has to survive: a `clear_rating` that rebuilt the
    // ActiveModel from defaults would pass a bare rating assertion.
    assert!(cleared.is_favorite, "is_favorite must survive");
    // Strict `>` is load-bearing, not incidental: a `clear_rating` that
    // never stamps `updated_at` leaves the two equal, which a `>=` would
    // accept. SQLite stores this column to microsecond precision and two
    // round trips separate the writes, so the comparison has room.
    assert!(
        cleared.updated_at > rated.updated_at,
        "clearing is a write and must stamp updated_at"
    );
    assert_eq!(cleared.name, rated.name);
    assert_eq!(cleared.slug, rated.slug);
    assert_eq!(cleared.servings, rated.servings);
    assert_eq!(cleared.instructions, rated.instructions);
    assert_eq!(cleared.ingredients, rated.ingredients);
    assert_eq!(cleared.tags, rated.tags);
    assert_eq!(cleared.created_at, rated.created_at);
}

#[tokio::test]
async fn recipe_create_and_get_all() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    assert_eq!(recipe.name, "Pasta");
    assert!(!recipe.is_favorite);
    assert_eq!(recipe.times_planned, 0);
    assert_eq!(recipe.servings, 4);

    let all = RecipeService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 1);
}

#[tokio::test]
async fn recipe_create_derives_slug_from_name() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pizza Margherita"))
        .await
        .unwrap();
    assert_eq!(recipe.slug, "pizza-margherita");
}

#[tokio::test]
async fn recipe_slug_collision_gets_suffix() {
    let db = setup_db().await;
    let first = RecipeService::create(&db, test_recipe_dto("Pizza"))
        .await
        .unwrap();
    let second = RecipeService::create(&db, test_recipe_dto("Pizza"))
        .await
        .unwrap();
    let third = RecipeService::create(&db, test_recipe_dto("Pizza"))
        .await
        .unwrap();
    assert_eq!(first.slug, "pizza");
    assert_eq!(second.slug, "pizza-2");
    assert_eq!(third.slug, "pizza-3");
}

#[tokio::test]
async fn recipe_slug_collision_stays_under_length_cap() {
    // Base name that, after slugify, is already at the 80-char cap. Two creates
    // with the same name force collision handling to truncate the base and
    // re-append the suffix so the final slug stays ≤ 80 chars.
    let db = setup_db().await;
    let long_name = "a".repeat(200);
    let first = RecipeService::create(&db, test_recipe_dto(&long_name))
        .await
        .unwrap();
    let second = RecipeService::create(&db, test_recipe_dto(&long_name))
        .await
        .unwrap();
    assert_eq!(first.slug.len(), 80);
    assert!(
        second.slug.len() <= 80,
        "second slug was {}",
        second.slug.len()
    );
    assert!(second.slug.ends_with("-2"));
    assert_ne!(first.slug, second.slug);
}

#[tokio::test]
async fn recipe_slug_survives_rename() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Untitled Recipe"))
        .await
        .unwrap();
    assert_eq!(recipe.slug, "untitled-recipe");

    let renamed = RecipeService::update(
        &db,
        recipe.id.clone(),
        UpdateRecipeDto {
            name: Some("Grandma's Bolognese".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed.name, "Grandma's Bolognese");
    // Slug is pinned at creation — renames do not rewrite it.
    assert_eq!(renamed.slug, "untitled-recipe");
}

#[tokio::test]
async fn recipe_get_by_slug() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let found = RecipeService::get_by_slug(&db, recipe.slug.clone())
        .await
        .unwrap()
        .expect("found by slug");
    assert_eq!(found.id, recipe.id);

    let missing = RecipeService::get_by_slug(&db, "does-not-exist".to_string())
        .await
        .unwrap();
    assert!(missing.is_none());
}

#[tokio::test]
async fn recipe_toggle_favorite() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    assert!(!recipe.is_favorite);

    let toggled = RecipeService::toggle_favorite(&db, recipe.id.clone())
        .await
        .unwrap();
    assert!(toggled.is_favorite);

    let toggled_back = RecipeService::toggle_favorite(&db, recipe.id)
        .await
        .unwrap();
    assert!(!toggled_back.is_favorite);
}

#[tokio::test]
async fn recipe_search() {
    let db = setup_db().await;
    RecipeService::create(&db, test_recipe_dto("Chicken Tacos"))
        .await
        .unwrap();
    RecipeService::create(&db, test_recipe_dto("Beef Stew"))
        .await
        .unwrap();
    RecipeService::create(&db, test_recipe_dto("Chicken Soup"))
        .await
        .unwrap();

    let results = RecipeService::search(&db, "Chicken".to_string())
        .await
        .unwrap();
    assert_eq!(results.len(), 2);
}

#[tokio::test]
async fn recipe_update_partial() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let update = UpdateRecipeDto {
        name: Some("Pasta Carbonara".to_string()),
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: Some(6),
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: None,
    };
    let updated = RecipeService::update(&db, recipe.id, update).await.unwrap();
    assert_eq!(updated.name, "Pasta Carbonara");
    assert_eq!(updated.servings, 6);
    // Instructions unchanged
    assert_eq!(updated.instructions, "Mix and cook");
    // Going from 4 servings to 6 without new ingredients scales every stored
    // amount by 1.5. A discrete count keeps its fractional value.
    let stored = stored_ingredients(&updated.ingredients);
    assert_eq!(single_value(&stored[0]), 3.0, "flour");
    assert_eq!(single_value(&stored[1]), 4.5, "eggs");
}

fn stored_ingredients(json: &str) -> Vec<IngredientDto> {
    serde_json::from_str(json).expect("stored ingredients parse")
}

fn single_value(ingredient: &IngredientDto) -> f64 {
    match &ingredient.amount {
        IngredientAmountDto::Single { value } => *value,
        IngredientAmountDto::Range { .. } => panic!("{} has a range amount", ingredient.name),
    }
}

#[tokio::test]
async fn recipe_update_servings_with_ingredients_stores_them_unscaled() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let mut sent = test_recipe_dto("Pasta").ingredients;
    sent.truncate(1);
    sent[0].amount = IngredientAmountDto::Single { value: 5.0 };

    let update = UpdateRecipeDto {
        servings: Some(6),
        ingredients: Some(sent),
        ..Default::default()
    };
    let updated = RecipeService::update(&db, recipe.id, update).await.unwrap();

    assert_eq!(updated.servings, 6);
    let stored = stored_ingredients(&updated.ingredients);
    assert_eq!(stored.len(), 1);
    assert_eq!(single_value(&stored[0]), 5.0);
}

#[tokio::test]
async fn recipe_update_same_servings_leaves_ingredients_untouched() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let update = UpdateRecipeDto {
        servings: Some(4),
        ..Default::default()
    };
    let updated = RecipeService::update(&db, recipe.id, update).await.unwrap();

    assert_eq!(updated.servings, 4);
    assert_eq!(updated.ingredients, recipe.ingredients);
}

#[tokio::test]
async fn recipe_update_servings_rescales_ranges_and_alternatives() {
    let db = setup_db().await;
    let mut dto = test_recipe_dto("Garlic Bread");
    dto.ingredients = vec![IngredientDto {
        name: "garlic".to_string(),
        prep: Some("minced".to_string()),
        amount: IngredientAmountDto::Range { min: 2.0, max: 3.0 },
        unit: "clove".to_string(),
        notes: Some("fresh".to_string()),
        or_alternative: Some(Box::new(IngredientDto {
            name: "garlic powder".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 0.5 },
            unit: "tsp".to_string(),
            notes: None,
            or_alternative: None,
        })),
    }];
    let recipe = RecipeService::create(&db, dto).await.unwrap();

    let update = UpdateRecipeDto {
        servings: Some(8),
        ..Default::default()
    };
    let updated = RecipeService::update(&db, recipe.id, update).await.unwrap();

    let stored = stored_ingredients(&updated.ingredients);
    // Only the amounts change; every other ingredient field survives the rescale.
    let garlic = &stored[0];
    assert_eq!(
        (
            garlic.name.as_str(),
            garlic.prep.as_deref(),
            garlic.unit.as_str(),
            garlic.notes.as_deref(),
        ),
        ("garlic", Some("minced"), "clove", Some("fresh")),
    );
    match &stored[0].amount {
        IngredientAmountDto::Range { min, max } => assert_eq!((*min, *max), (4.0, 6.0)),
        IngredientAmountDto::Single { .. } => panic!("garlic must keep its range"),
    }
    let alternative = stored[0].or_alternative.as_ref().expect("alternative kept");
    assert_eq!(single_value(alternative), 1.0);
}

#[tokio::test]
async fn recipe_update_from_nonpositive_stored_servings_skips_rescale() {
    // A stored count below 1 gives no ratio to scale by, so the update only
    // repairs the count.
    // The row is written directly, so this test does not depend on whether
    // `create` accepts a count below 1.
    let db = setup_db().await;
    let created = RecipeService::create(&db, test_recipe_dto("Broken Pasta"))
        .await
        .unwrap();
    let mut row = created.into_active_model();
    row.servings = Set(0);
    let recipe = fewd_lib::entities::recipe::Entity::update(row)
        .exec(&db)
        .await
        .unwrap();

    let update = UpdateRecipeDto {
        servings: Some(4),
        ..Default::default()
    };
    let updated = RecipeService::update(&db, recipe.id, update).await.unwrap();

    assert_eq!(updated.servings, 4);
    assert_eq!(updated.ingredients, recipe.ingredients);
}

#[tokio::test]
async fn recipe_update_rejects_nonpositive_servings_without_writing() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    for servings in [0, -1] {
        let update = UpdateRecipeDto {
            name: Some("Renamed".to_string()),
            servings: Some(servings),
            ..Default::default()
        };
        let result = RecipeService::update(&db, recipe.id.clone(), update).await;
        assert!(
            matches!(
                result,
                Err(ServiceError::Validation(ValidationError::NonPositiveServings(n))) if n == servings
            ),
            "servings {servings} must be rejected: {result:?}"
        );
    }

    let reloaded = RecipeService::get_by_id(&db, recipe.id)
        .await
        .unwrap()
        .expect("recipe still exists");
    assert_eq!(reloaded.name, "Pasta");
    assert_eq!(reloaded.servings, 4);
    assert_eq!(reloaded.ingredients, recipe.ingredients);
}

#[tokio::test]
async fn shopping_quantities_survive_a_servings_change() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    MealService::create(
        &db,
        CreateMealDto {
            date: "2025-06-10".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: person.id,
                recipe_id: recipe.id.clone(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();
    let totals = || async {
        let list = ShoppingService::get_shopping_list(
            &db,
            "2025-06-09".to_string(),
            "2025-06-15".to_string(),
        )
        .await
        .unwrap();
        let mut totals: Vec<(String, f64)> = list
            .into_iter()
            .map(|agg| match agg.total_amount {
                Some(IngredientAmountDto::Single { value }) => (agg.ingredient_name, value),
                other => panic!("{} totals to {other:?}", agg.ingredient_name),
            })
            .collect();
        totals.sort_by(|a, b| a.0.cmp(&b.0));
        totals
    };
    let before = totals().await;

    let update = UpdateRecipeDto {
        servings: Some(6),
        ..Default::default()
    };
    RecipeService::update(&db, recipe.id, update).await.unwrap();
    let after = totals().await;

    assert_eq!(before.len(), 2, "{before:?}");
    assert_eq!(before.len(), after.len());
    for ((name, was), (after_name, now)) in before.iter().zip(&after) {
        assert_eq!(name, after_name, "{before:?} vs {after:?}");
        assert!((was - now).abs() < 1e-9, "{name}: {was} became {now}");
    }
}

#[tokio::test]
async fn rounded_shopping_list_rounds_totals_and_keeps_sources() {
    let db = setup_db().await;
    let mut dto = test_recipe_dto("Lemon Potatoes");
    dto.ingredients = vec![
        IngredientDto {
            name: "lemon".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 3.5 },
            unit: String::new(),
            notes: None,
            or_alternative: None,
        },
        IngredientDto {
            name: "potatoes".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 7.0 },
            unit: "lb".to_string(),
            notes: None,
            or_alternative: None,
        },
    ];
    let recipe = RecipeService::create(&db, dto).await.unwrap();
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    // The recipe serves 4 and the meal serves 1, so the aggregate totals are
    // 0.88 lemons (rounded to two decimals) and 1.75 lb of potatoes.
    let meal = MealService::create(
        &db,
        CreateMealDto {
            date: "2025-06-10".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: person.id,
                recipe_id: recipe.id.clone(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let list = ShoppingService::get_shopping_list_rounded(
        &db,
        "2025-06-09".to_string(),
        "2025-06-15".to_string(),
    )
    .await
    .unwrap();

    let expected = [("lemon", 1.0, "count"), ("potatoes", 2.0, "graduated")];
    assert_eq!(list.len(), expected.len());
    for (item, (name, buy, class)) in list.iter().zip(expected) {
        assert_eq!(item.aggregate.ingredient_name, name);
        let shopping = item.shopping.as_ref().unwrap();
        assert!(
            matches!(shopping.amount, IngredientAmountDto::Single { value } if value == buy),
            "{name}: {:?}",
            shopping.amount
        );
        assert_eq!(serde_json::to_value(shopping.class).unwrap(), class);
        assert!(shopping.rounded);

        let [source] = item.aggregate.items.as_slice() else {
            panic!("{name} should have one source: {:?}", item.aggregate.items);
        };
        assert_eq!(source.meal_id, meal.id);
        assert_eq!(source.meal_date, "2025-06-10");
        assert_eq!(source.meal_type, "Dinner");
        assert_eq!(source.source_name.as_deref(), Some("Lemon Potatoes"));
    }
}

#[tokio::test]
async fn recipe_delete() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    RecipeService::delete(&db, recipe.id.clone()).await.unwrap();
    let found = RecipeService::get_by_id(&db, recipe.id).await.unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn recipe_not_found_error() {
    let db = setup_db().await;
    let result = RecipeService::toggle_favorite(&db, "nonexistent-id".to_string()).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn recipe_set_rating() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    assert!(recipe.rating.is_none());

    let update = UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: Some(Some(4.0)),
    };
    let updated = RecipeService::update(&db, recipe.id.clone(), update)
        .await
        .unwrap();
    assert_eq!(updated.rating, Some(4.0));

    // Verify persisted after re-fetch
    let fetched = RecipeService::get_by_id(&db, recipe.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.rating, Some(4.0));
}

#[tokio::test]
async fn recipe_rating_rejects_invalid_values() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    // Too low
    let update = UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: Some(Some(0.0)),
    };
    assert!(matches!(
        RecipeService::update(&db, recipe.id.clone(), update).await,
        Err(ServiceError::Validation(ValidationError::RatingOutOfRange(
            _
        )))
    ));

    // Too high
    let update = UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: Some(Some(5.5)),
    };
    assert!(matches!(
        RecipeService::update(&db, recipe.id.clone(), update).await,
        Err(ServiceError::Validation(ValidationError::RatingOutOfRange(
            _
        )))
    ));

    // Below minimum (0.4 rounds to 0, which is < 1)
    let update = UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: Some(Some(0.4)),
    };
    assert!(matches!(
        RecipeService::update(&db, recipe.id, update).await,
        Err(ServiceError::Validation(ValidationError::RatingOutOfRange(
            _
        )))
    ));
}

fn minutes(value: i32) -> TimeValueDto {
    TimeValueDto {
        value,
        unit: "minutes".to_string(),
    }
}

#[tokio::test]
async fn recipe_create_rejects_unrecognized_time_unit_and_inserts_nothing() {
    // An unrecognized unit would store total_minutes = NULL, which hides
    // the recipe from every time-filtered search behind a success response.
    let db = setup_db().await;
    let result = RecipeService::create(
        &db,
        CreateRecipeDto {
            total_time: Some(TimeValueDto {
                value: 2,
                unit: "fortnights".to_string(),
            }),
            ..test_recipe_dto("Pasta")
        },
    )
    .await;

    assert!(matches!(
        result,
        Err(ServiceError::Validation(
            ValidationError::UnrecognizedTimeUnit {
                field: "total_time",
                ..
            }
        ))
    ));
    assert!(RecipeService::get_all(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn recipe_update_rejects_changed_bad_unit_and_leaves_row_unchanged() {
    let db = setup_db().await;
    let recipe = RecipeService::create(
        &db,
        CreateRecipeDto {
            cook_time: Some(minutes(20)),
            total_time: Some(minutes(30)),
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap();

    let result = RecipeService::update(
        &db,
        recipe.id.clone(),
        UpdateRecipeDto {
            name: Some("Renamed".to_string()),
            cook_time: Some(Some(TimeValueDto {
                value: 4,
                unit: "sols".to_string(),
            })),
            ..Default::default()
        },
    )
    .await;

    assert!(matches!(
        result,
        Err(ServiceError::Validation(
            ValidationError::UnrecognizedTimeUnit {
                field: "cook_time",
                ..
            }
        ))
    ));
    let reloaded = RecipeService::get_by_id(&db, recipe.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reloaded, recipe, "a rejected update writes nothing");
}

#[tokio::test]
async fn recipe_create_stores_time_units_in_canonical_form() {
    let db = setup_db().await;
    let recipe = RecipeService::create(
        &db,
        CreateRecipeDto {
            prep_time: Some(TimeValueDto {
                value: 15,
                unit: "Mins".to_string(),
            }),
            total_time: Some(TimeValueDto {
                value: 2,
                unit: "hr".to_string(),
            }),
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap();

    assert_eq!(
        recipe.prep_time.as_deref(),
        Some(r#"{"value":15,"unit":"minutes"}"#)
    );
    assert_eq!(
        recipe.total_time.as_deref(),
        Some(r#"{"value":2,"unit":"hours"}"#)
    );
    assert_eq!(recipe.total_minutes, Some(120));
}

#[tokio::test]
async fn recipe_update_resending_a_legacy_unit_unchanged_succeeds() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let legacy_total = r#"{"value":3,"unit":"fortnights"}"#;
    let mut row = recipe.into_active_model();
    row.total_time = Set(Some(legacy_total.to_string()));
    let recipe = fewd_lib::entities::recipe::Entity::update(row)
        .exec(&db)
        .await
        .unwrap();

    let updated = RecipeService::update(
        &db,
        recipe.id,
        UpdateRecipeDto {
            name: Some("Pasta Night".to_string()),
            total_time: Some(Some(TimeValueDto {
                value: 3,
                unit: "fortnights".to_string(),
            })),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    assert_eq!(updated.name, "Pasta Night");
    assert_eq!(updated.total_time.as_deref(), Some(legacy_total));
    assert_eq!(updated.total_minutes, None);
}

#[tokio::test]
async fn imported_recipe_with_an_unusable_time_is_created_without_it() {
    // AI import paths sanitize before create, so a model-invented unit costs
    // one time field instead of the whole import.
    let db = setup_db().await;
    let mut dto = CreateRecipeDto {
        prep_time: Some(minutes(10)),
        total_time: Some(TimeValueDto {
            value: 1,
            unit: "moons".to_string(),
        }),
        ..test_recipe_dto("Imported Stew")
    };
    drop_unusable_import_times(&mut dto);

    let recipe = RecipeService::create(&db, dto).await.unwrap();
    assert_eq!(
        recipe.prep_time.as_deref(),
        Some(r#"{"value":10,"unit":"minutes"}"#)
    );
    assert_eq!(
        recipe.total_time.as_deref(),
        Some(r#"{"value":10,"unit":"minutes"}"#),
        "the dropped total is derived from prep instead"
    );
}

#[tokio::test]
async fn recipe_update_cook_time_moves_total_and_time_filtered_search() {
    // A 10 + 20 = 30 minute recipe whose cook time grows to 90 must stop
    // answering a 35-minute search, whether or not the caller also resends
    // the stale total the way the web form does.
    for resend_stale_total in [false, true] {
        let db = setup_db().await;
        let recipe = RecipeService::create(
            &db,
            CreateRecipeDto {
                prep_time: Some(minutes(10)),
                cook_time: Some(minutes(20)),
                total_time: Some(minutes(30)),
                ..test_recipe_dto("Pasta")
            },
        )
        .await
        .unwrap();

        let updated = RecipeService::update(
            &db,
            recipe.id,
            UpdateRecipeDto {
                prep_time: resend_stale_total.then(|| Some(minutes(10))),
                cook_time: Some(Some(minutes(90))),
                total_time: resend_stale_total.then(|| Some(minutes(30))),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(
            updated.total_time.as_deref(),
            Some(r#"{"value":100,"unit":"minutes"}"#),
            "resend_stale_total = {resend_stale_total}"
        );
        assert_eq!(updated.total_minutes, Some(100));
        let quick = RecipeService::search_filtered(
            &db,
            SearchFilters {
                max_total_time_minutes: Some(35),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(
            quick.is_empty(),
            "resend_stale_total = {resend_stale_total}"
        );
    }
}

#[tokio::test]
async fn recipe_create_without_total_derives_it_from_prep_and_cook() {
    let db = setup_db().await;
    let recipe = RecipeService::create(
        &db,
        CreateRecipeDto {
            prep_time: Some(minutes(15)),
            cook_time: Some(minutes(45)),
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap();

    assert_eq!(
        recipe.total_time.as_deref(),
        Some(r#"{"value":60,"unit":"minutes"}"#)
    );
    assert_eq!(recipe.total_minutes, Some(60));
}

// --- MealService Tests ---

#[tokio::test]
async fn meal_create_and_query_date_range() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id.clone(),
            recipe_id: recipe.id.clone(),
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    // Query that includes this date
    let meals = MealService::get_all_for_date_range(
        &db,
        "2025-06-09".to_string(),
        "2025-06-11".to_string(),
    )
    .await
    .unwrap();
    assert_eq!(meals.len(), 1);
    assert_eq!(meals[0].meal_type, MealType::Dinner);

    // Query that misses this date
    let meals = MealService::get_all_for_date_range(
        &db,
        "2025-06-01".to_string(),
        "2025-06-09".to_string(),
    )
    .await
    .unwrap();
    assert_eq!(meals.len(), 0);
}

#[tokio::test]
async fn meal_increments_recipe_times_planned() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    assert_eq!(recipe.times_planned, 0);

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id,
            recipe_id: recipe.id.clone(),
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let updated_recipe = RecipeService::get_by_id(&db, recipe.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated_recipe.times_planned, 1);
    assert!(updated_recipe.last_planned.is_some());
}

#[tokio::test]
async fn meal_with_adhoc_items() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Breakfast,
        order_index: 0,
        servings: vec![PersonServingDto::Adhoc {
            person_id: person.id,
            adhoc_items: vec![IngredientDto {
                name: "banana".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 1.0 },
                unit: "whole".to_string(),
                notes: None,
                or_alternative: None,
            }],
            notes: None,
        }],
    };
    let meal = MealService::create(&db, meal_dto).await.unwrap();
    assert_eq!(meal.meal_type, MealType::Breakfast);
}

#[tokio::test]
async fn meal_delete() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Lunch,
        order_index: 1,
        servings: vec![PersonServingDto::Adhoc {
            person_id: person.id,
            adhoc_items: vec![],
            notes: None,
        }],
    };
    let meal = MealService::create(&db, meal_dto).await.unwrap();
    MealService::delete(&db, meal.id.clone()).await.unwrap();
    let found = MealService::get_by_id(&db, meal.id).await.unwrap();
    assert!(found.is_none());
}

// --- ShoppingService Tests ---

#[tokio::test]
async fn shopping_list_empty_range() {
    let db = setup_db().await;
    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();
    assert!(list.is_empty());
}

#[tokio::test]
async fn shopping_list_aggregates_recipe_ingredients() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    // Create a meal with 1 serving (recipe has 4 servings, so scale = 0.25)
    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id,
            recipe_id: recipe.id,
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();

    // Should have 2 ingredients (flour, eggs) scaled to 1/4
    assert_eq!(list.len(), 2);

    let eggs = list.iter().find(|i| i.ingredient_name == "eggs").unwrap();
    assert_eq!(eggs.items.len(), 1);

    let flour = list.iter().find(|i| i.ingredient_name == "flour").unwrap();
    assert_eq!(flour.items.len(), 1);
}

#[tokio::test]
async fn shopping_list_includes_adhoc() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Breakfast,
        order_index: 0,
        servings: vec![PersonServingDto::Adhoc {
            person_id: person.id,
            adhoc_items: vec![IngredientDto {
                name: "banana".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 2.0 },
                unit: "whole".to_string(),
                notes: None,
                or_alternative: None,
            }],
            notes: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();

    assert_eq!(list.len(), 1);
    assert_eq!(list[0].ingredient_name, "banana");
}

// --- Recipe Scaling Tests ---

#[tokio::test]
async fn recipe_scale_preview_doubles_ingredients() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let ingredients: Vec<IngredientDto> = serde_json::from_str(&recipe.ingredients).unwrap();
    let ratio = 8.0 / recipe.servings as f64; // 4 → 8 servings
    let result = recipe_scaler::scale_ingredients(&ingredients, ratio);

    assert_eq!(result.ingredients.len(), 2);
    match &result.ingredients[0].amount {
        IngredientAmountDto::Single { value } => assert_eq!(*value, 4.0), // 2 cups * 2
        _ => panic!("expected Single"),
    }
    match &result.ingredients[1].amount {
        IngredientAmountDto::Single { value } => assert_eq!(*value, 6.0), // 3 eggs * 2
        _ => panic!("expected Single"),
    }
    // Eggs are "whole" (discrete), but 6.0 is whole → no flag
    assert!(result.flagged.is_empty());
}

#[tokio::test]
async fn recipe_scale_rounds_and_flags_fractional_discrete() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let ingredients: Vec<IngredientDto> = serde_json::from_str(&recipe.ingredients).unwrap();
    let ratio = 6.0 / recipe.servings as f64; // 4 → 6 servings (1.5x)
    let result = recipe_scaler::scale_ingredients(&ingredients, ratio);

    // Flour: 2 * 1.5 = 3.0 cups is continuous, so it is neither rounded nor
    // flagged. Eggs: 3 * 1.5 = 4.5 whole rounds to 5 and is flagged.
    match &result.ingredients[0].amount {
        IngredientAmountDto::Single { value } => assert_eq!(*value, 3.0),
        _ => panic!("expected Single"),
    }
    match &result.ingredients[1].amount {
        IngredientAmountDto::Single { value } => assert_eq!(*value, 5.0),
        _ => panic!("expected Single"),
    }
    assert_eq!(result.flagged.len(), 1);
    assert_eq!(result.flagged[0].name, "eggs");
    assert_eq!(result.flagged[0].scaled_value, 4.5);
}

#[tokio::test]
async fn recipe_create_with_parent_id() {
    let db = setup_db().await;
    let parent = RecipeService::create(&db, test_recipe_dto("Original"))
        .await
        .unwrap();

    let mut child_dto = test_recipe_dto("Original (8 servings)");
    child_dto.parent_recipe_id = Some(parent.id.clone());
    child_dto.source = "scaled".to_string();
    child_dto.servings = 8;

    let child = RecipeService::create(&db, child_dto).await.unwrap();
    assert_eq!(child.parent_recipe_id, Some(parent.id.clone()));
    assert_eq!(child.source, "scaled");
    assert_eq!(child.servings, 8);

    // Verify persists on re-fetch
    let fetched = RecipeService::get_by_id(&db, child.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.parent_recipe_id, Some(parent.id));
}

// --- Recipe Enhancement Tests ---

#[tokio::test]
async fn recipe_enhance_injects_amounts() {
    let db = setup_db().await;

    let mut dto = test_recipe_dto("Pancakes");
    dto.instructions = "Mix flour until smooth.\nAdd eggs and stir.".to_string();
    let recipe = RecipeService::create(&db, dto).await.unwrap();

    let ingredients: Vec<IngredientDto> = serde_json::from_str(&recipe.ingredients).unwrap();
    let result = recipe_enhancer::enhance_instructions(&ingredients, &recipe.instructions);

    // flour (2 cups) should be injected in first line
    assert!(result.enhanced_text.contains("**2 cups flour**"));
    // eggs (3 whole) should be injected in second line
    assert!(result.enhanced_text.contains("**3 whole eggs**"));
    assert_eq!(result.injection_count, 2);
}

#[tokio::test]
async fn recipe_enhance_skips_already_numbered() {
    let db = setup_db().await;

    let mut dto = test_recipe_dto("Pancakes");
    dto.instructions = "Add 2 cups flour to bowl.".to_string();
    let recipe = RecipeService::create(&db, dto).await.unwrap();

    let ingredients: Vec<IngredientDto> = serde_json::from_str(&recipe.ingredients).unwrap();
    let result = recipe_enhancer::enhance_instructions(&ingredients, &recipe.instructions);

    // Should NOT inject because "flour" already has "2 cups" before it
    assert_eq!(result.enhanced_text, "Add 2 cups flour to bowl.");
    assert_eq!(result.injection_count, 0);
}

// --- SeedData Tests ---

#[tokio::test]
async fn seed_data_populates_empty_db() {
    let db = setup_db().await;
    seed_data::seed_if_empty(&db).await.unwrap();

    let people = PersonService::get_all(&db).await.unwrap();
    assert_eq!(people.len(), 4);

    let names: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"Alex"));
    assert!(names.contains(&"Jordan"));
    assert!(names.contains(&"Sam"));
    assert!(names.contains(&"Pat"));
}

#[tokio::test]
async fn seed_data_skips_nonempty_db() {
    let db = setup_db().await;
    PersonService::create(&db, test_person_dto("Existing"))
        .await
        .unwrap();

    seed_data::seed_if_empty(&db).await.unwrap();

    let people = PersonService::get_all(&db).await.unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].name, "Existing");
}

// --- MealTemplateService Tests ---

#[tokio::test]
async fn meal_template_create_and_get_all() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let dto = CreateMealTemplateDto {
        name: "Weeknight Pasta".to_string(),
        meal_type: MealType::Dinner,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id.clone(),
            recipe_id: recipe.id.clone(),
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    let template = MealTemplateService::create(&db, dto).await.unwrap();
    assert_eq!(template.name, "Weeknight Pasta");
    assert_eq!(template.meal_type, MealType::Dinner);

    let all = MealTemplateService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Weeknight Pasta");
}

#[tokio::test]
async fn meal_template_update() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let dto = CreateMealTemplateDto {
        name: "Quick Brekkie".to_string(),
        meal_type: MealType::Breakfast,
        servings: vec![PersonServingDto::Adhoc {
            person_id: person.id.clone(),
            adhoc_items: vec![IngredientDto {
                name: "toast".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 2.0 },
                unit: "slices".to_string(),
                notes: None,
                or_alternative: None,
            }],
            notes: None,
        }],
    };
    let template = MealTemplateService::create(&db, dto).await.unwrap();

    let update = fewd_lib::dto::UpdateMealTemplateDto {
        name: Some("Sunday Brekkie".to_string()),
        meal_type: None,
        servings: None,
    };
    let updated = MealTemplateService::update(&db, template.id, update)
        .await
        .unwrap();
    assert_eq!(updated.name, "Sunday Brekkie");
    assert_eq!(updated.meal_type, MealType::Breakfast);
}

#[tokio::test]
async fn meal_template_delete() {
    let db = setup_db().await;

    let dto = CreateMealTemplateDto {
        name: "To Delete".to_string(),
        meal_type: MealType::Lunch,
        servings: vec![],
    };
    let template = MealTemplateService::create(&db, dto).await.unwrap();
    MealTemplateService::delete(&db, template.id.clone())
        .await
        .unwrap();
    let found = MealTemplateService::get_by_id(&db, template.id)
        .await
        .unwrap();
    assert!(found.is_none());
}

#[tokio::test]
async fn meal_template_create_from_meal() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    // Create a meal first
    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id.clone(),
            recipe_id: recipe.id.clone(),
            servings_count: 2.0,
            notes: Some("extra cheese".to_string()),
            day_of_note: None,
        }],
    };
    let meal = MealService::create(&db, meal_dto).await.unwrap();

    // Create template from meal
    let template = MealTemplateService::create_from_meal(&db, meal.id, "Pasta Night".to_string())
        .await
        .unwrap();
    assert_eq!(template.name, "Pasta Night");
    assert_eq!(template.meal_type, MealType::Dinner);

    // Verify servings were copied correctly
    let servings: Vec<PersonServingDto> = serde_json::from_str(&template.servings).unwrap();
    assert_eq!(servings.len(), 1);
    match &servings[0] {
        PersonServingDto::Recipe {
            person_id,
            recipe_id,
            servings_count,
            notes,
            ..
        } => {
            assert_eq!(person_id, &person.id);
            assert_eq!(recipe_id, &recipe.id);
            assert_eq!(*servings_count, 2.0);
            assert_eq!(notes, &Some("extra cheese".to_string()));
        }
        _ => panic!("Expected Recipe serving"),
    }
}

// --- SuggestionService Tests ---

#[tokio::test]
async fn suggestion_recent_favorites() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let pasta = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let soup = RecipeService::create(&db, test_recipe_dto("Soup"))
        .await
        .unwrap();

    let today = chrono::Local::now().date_naive();
    let yesterday = (today - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let two_days_ago = (today - chrono::Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();

    // Pasta used twice, soup once
    for date in [&yesterday, &two_days_ago] {
        MealService::create(
            &db,
            CreateMealDto {
                date: date.clone(),
                meal_type: MealType::Dinner,
                order_index: 2,
                servings: vec![PersonServingDto::Recipe {
                    person_id: person.id.clone(),
                    recipe_id: pasta.id.clone(),
                    servings_count: 1.0,
                    notes: None,
                    day_of_note: None,
                }],
            },
        )
        .await
        .unwrap();
    }
    MealService::create(
        &db,
        CreateMealDto {
            date: yesterday.clone(),
            meal_type: MealType::Lunch,
            order_index: 1,
            servings: vec![PersonServingDto::Recipe {
                person_id: person.id.clone(),
                recipe_id: soup.id.clone(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let suggestions = SuggestionService::get_suggestions(&db, vec![person.id.clone()], today)
        .await
        .unwrap();

    assert_eq!(suggestions.recent_favorites.len(), 2);
    // Pasta should be first (used 2 times vs 1)
    assert_eq!(suggestions.recent_favorites[0].recipe_name, "Pasta");
    assert_eq!(suggestions.recent_favorites[1].recipe_name, "Soup");
}

#[tokio::test]
async fn suggestion_forgotten_hits() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Old Favorite"))
        .await
        .unwrap();

    // Set a high rating via update. times_planned is bumped below by creating
    // meals; last_planned is backdated below via a direct ActiveModel write.
    let update = UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days: None,
        freezer_friendly: None,
        make_ahead_notes: None,
        is_favorite: None,
        rating: Some(Some(5.0)),
    };
    RecipeService::update(&db, recipe.id.clone(), update)
        .await
        .unwrap();

    // We need times_planned >= 3. Create 3 meals to trigger increment_recipe_usage.
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let old_date = (chrono::Local::now().date_naive() - chrono::Duration::days(60))
        .format("%Y-%m-%d")
        .to_string();

    for i in 0..3 {
        MealService::create(
            &db,
            CreateMealDto {
                date: old_date.clone(),
                meal_type: MealType::Dinner,
                order_index: i,
                servings: vec![PersonServingDto::Recipe {
                    person_id: person.id.clone(),
                    recipe_id: recipe.id.clone(),
                    servings_count: 1.0,
                    notes: None,
                    day_of_note: None,
                }],
            },
        )
        .await
        .unwrap();
    }

    // increment_recipe_usage sets last_planned to Utc::now(), so we need to
    // manually push it back to 60 days ago for the forgotten-hits filter
    let old_last_planned = chrono::Utc::now() - chrono::Duration::days(60);
    let fetched = RecipeService::get_by_id(&db, recipe.id.clone())
        .await
        .unwrap()
        .unwrap();
    let mut active: fewd_lib::entities::recipe::ActiveModel = fetched.into_active_model();
    active.last_planned = Set(Some(old_last_planned));
    fewd_lib::entities::recipe::Entity::update(active)
        .exec(&db)
        .await
        .unwrap();

    let today = chrono::Local::now().date_naive();
    let suggestions = SuggestionService::get_suggestions(&db, vec![person.id.clone()], today)
        .await
        .unwrap();

    assert!(!suggestions.forgotten_hits.is_empty());
    assert_eq!(suggestions.forgotten_hits[0].recipe_name, "Old Favorite");
}

#[tokio::test]
async fn suggestion_untried() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let bob = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    // Alice has had this recipe, Bob hasn't
    let today_str = chrono::Local::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    MealService::create(
        &db,
        CreateMealDto {
            date: today_str,
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id.clone(),
                recipe_id: recipe.id.clone(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let today = chrono::Local::now().date_naive();

    // For Bob, the recipe should appear as untried
    let bob_suggestions = SuggestionService::get_suggestions(&db, vec![bob.id.clone()], today)
        .await
        .unwrap();
    let untried_ids: Vec<&str> = bob_suggestions
        .untried
        .iter()
        .map(|s| s.recipe_id.as_str())
        .collect();
    assert!(untried_ids.contains(&recipe.id.as_str()));

    // For Alice, the recipe should NOT appear as untried
    let alice_suggestions = SuggestionService::get_suggestions(&db, vec![alice.id.clone()], today)
        .await
        .unwrap();
    let alice_untried_ids: Vec<&str> = alice_suggestions
        .untried
        .iter()
        .map(|s| s.recipe_id.as_str())
        .collect();
    assert!(!alice_untried_ids.contains(&recipe.id.as_str()));
}

#[tokio::test]
async fn suggestion_empty_history() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let today = chrono::Local::now().date_naive();
    let suggestions = SuggestionService::get_suggestions(&db, vec![person.id.clone()], today)
        .await
        .unwrap();

    // No meals → no recent favorites
    assert!(suggestions.recent_favorites.is_empty());
    // Recipe should appear as untried
    assert_eq!(suggestions.untried.len(), 1);
    assert_eq!(suggestions.untried[0].recipe_id, recipe.id);
}

// --- SettingsService Tests ---

#[tokio::test]
async fn settings_set_and_get() {
    let db = setup_db().await;
    SettingsService::set(&db, "test_key".to_string(), "test_value".to_string())
        .await
        .unwrap();
    let value = SettingsService::get(&db, "test_key".to_string())
        .await
        .unwrap();
    assert_eq!(value, Some("test_value".to_string()));
}

#[tokio::test]
async fn settings_get_nonexistent_returns_none() {
    let db = setup_db().await;
    let value = SettingsService::get(&db, "missing_key".to_string())
        .await
        .unwrap();
    assert!(value.is_none());
}

#[tokio::test]
async fn settings_set_overwrites_existing() {
    let db = setup_db().await;
    SettingsService::set(&db, "key".to_string(), "old_value".to_string())
        .await
        .unwrap();
    SettingsService::set(&db, "key".to_string(), "new_value".to_string())
        .await
        .unwrap();
    let value = SettingsService::get(&db, "key".to_string()).await.unwrap();
    assert_eq!(value, Some("new_value".to_string()));
}

#[tokio::test]
async fn settings_delete() {
    let db = setup_db().await;
    SettingsService::set(&db, "key".to_string(), "value".to_string())
        .await
        .unwrap();
    SettingsService::delete(&db, "key".to_string())
        .await
        .unwrap();
    let value = SettingsService::get(&db, "key".to_string()).await.unwrap();
    assert!(value.is_none());
}

// --- PromptBuilder Tests ---

#[tokio::test]
async fn prompt_builder_person_context() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let context = PromptBuilder::build_person_context(&[person]);

    assert!(context.contains("Alice"));
    assert!(context.contains("olives"));
    assert!(context.contains("pasta"));
}

#[tokio::test]
async fn prompt_builder_recipe_context() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Chicken Tacos"))
        .await
        .unwrap();

    let context = PromptBuilder::build_recipe_context(&recipe);

    assert!(context.contains("Chicken Tacos"));
    assert!(context.contains("flour"));
    assert!(context.contains("eggs"));
    assert!(context.contains("4")); // servings
}

#[tokio::test]
async fn prompt_builder_meal_history_context() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id.clone(),
            recipe_id: recipe.id.clone(),
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    let meal = MealService::create(&db, meal_dto).await.unwrap();

    let context = PromptBuilder::build_meal_history_context(&[meal], &[recipe]);

    assert!(context.contains("2025-06-10"));
    assert!(context.contains("Dinner"));
    assert!(context.contains("Pasta"));
}

// --- Recipe Adapter Tests ---

#[test]
fn adapter_build_system_prompt_contains_schema() {
    let prompt = RecipeAdapter::build_system_prompt();
    assert!(prompt.contains("Return ONLY valid JSON"));
    assert!(prompt.contains("\"source\": \"ai_adapted\""));
    assert!(prompt.contains("\"ingredients\""));
    assert!(prompt.contains("\"instructions\""));
    assert!(prompt.contains("\"tags\""));
}

#[tokio::test]
async fn adapter_build_user_message_includes_context() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Steve"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Tacos"))
        .await
        .unwrap();

    let options = vec![PersonAdaptOptions {
        person_id: person.id.clone(),
        include_dietary_goals: true,
        include_dislikes: true,
        include_favorites: true,
    }];

    let message = RecipeAdapter::build_user_message(&recipe, &[person], &options, "Make it spicy");

    assert!(message.contains("Tacos"));
    assert!(message.contains("Steve"));
    assert!(message.contains("Make it spicy"));
}

#[tokio::test]
async fn adapter_filtered_people_excludes_dislikes() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let options = vec![PersonAdaptOptions {
        person_id: person.id.clone(),
        include_dietary_goals: true,
        include_dislikes: false,
        include_favorites: true,
    }];

    let filtered = RecipeAdapter::build_filtered_people(&[person], &options);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].dislikes, "[]");
}

#[test]
fn adapter_parse_response_valid_json() {
    let json = r#"{
        "name": "Keto Tacos",
        "description": "Low-carb tacos",
        "source": "something_wrong",
        "parent_recipe_id": null,
        "servings": 4,
        "instructions": "Step 1: Cook meat",
        "ingredients": [{"name": "ground beef", "amount": {"type": "single", "value": 1.0}, "unit": "lb", "notes": null}],
        "tags": ["keto"],
        "notes": "Adapted for keto",
        "icon": null,
        "nutrition_per_serving": null,
        "prep_time": null,
        "cook_time": null,
        "total_time": null,
        "portion_size": null
    }"#;

    let result = RecipeAdapter::parse_response(json, "original-123").unwrap();
    assert_eq!(result.name, "Keto Tacos");
    assert_eq!(result.source, "ai_adapted");
    assert_eq!(result.parent_recipe_id, Some("original-123".to_string()));
}

#[tokio::test]
async fn adapt_draft_carries_the_parents_make_ahead_facts() {
    let db = setup_db().await;
    let parent = RecipeService::create(
        &db,
        CreateRecipeDto {
            keeps_days: Some(4),
            freezer_friendly: Some(true),
            make_ahead_notes: Some("Reheat gently.".to_string()),
            ..test_recipe_dto("Chili")
        },
    )
    .await
    .unwrap();
    // The model's reply has no make-ahead fields, as in a real adaptation.
    let json = r#"{
        "name": "Vegetarian Chili",
        "source": "something_wrong",
        "servings": 4,
        "instructions": "Step 1: Simmer beans",
        "ingredients": [{"name": "beans", "amount": {"type": "single", "value": 2.0}, "unit": "cup", "notes": null}],
        "tags": []
    }"#;

    let draft = RecipeAdapter::draft_from_response(json, &parent).unwrap();

    assert_eq!(draft.parent_recipe_id, Some(parent.id.clone()));
    assert_eq!(draft.keeps_days, Some(4));
    assert_eq!(draft.freezer_friendly, Some(true));
    assert_eq!(draft.make_ahead_notes.as_deref(), Some("Reheat gently."));
}

#[test]
fn adapter_parse_response_strips_markdown_fences() {
    let json = "```json\n{\"name\": \"Test\", \"source\": \"x\", \"servings\": 2, \"instructions\": \"Do it\", \"ingredients\": [], \"tags\": []}\n```";

    let result = RecipeAdapter::parse_response(json, "parent-1").unwrap();
    assert_eq!(result.name, "Test");
    assert_eq!(result.source, "ai_adapted");
}

#[test]
fn adapter_parse_response_invalid_json() {
    let result = RecipeAdapter::parse_response("not json at all", "id-1");
    assert!(result.is_err());
}

#[test]
fn adapter_parse_response_drops_a_time_create_would_reject() {
    // The draft goes back to the web form, whose unit select cannot show a
    // model-invented unit, so saving it would fail with no visible cause.
    let json = r#"{"name": "Test", "source": "x", "servings": 2, "instructions": "Do it",
        "ingredients": [], "tags": [],
        "prep_time": {"value": 10, "unit": "minutes"},
        "cook_time": {"value": 2, "unit": "moons"}}"#;

    let result = RecipeAdapter::parse_response(json, "parent-1").unwrap();
    assert!(result.prep_time.is_some());
    assert!(result.cook_time.is_none());
}

#[tokio::test]
async fn settings_increment_token_usage() {
    let db = setup_db().await;

    // Set initial values
    SettingsService::set(&db, "token_usage_input".to_string(), "100".to_string())
        .await
        .unwrap();
    SettingsService::set(&db, "token_usage_output".to_string(), "50".to_string())
        .await
        .unwrap();
    SettingsService::set(&db, "token_usage_requests".to_string(), "3".to_string())
        .await
        .unwrap();

    // Increment
    SettingsService::increment_token_usage(&db, 200, 75).await;

    let input = SettingsService::get(&db, "token_usage_input".to_string())
        .await
        .unwrap()
        .unwrap();
    let output = SettingsService::get(&db, "token_usage_output".to_string())
        .await
        .unwrap()
        .unwrap();
    let requests = SettingsService::get(&db, "token_usage_requests".to_string())
        .await
        .unwrap()
        .unwrap();

    assert_eq!(input, "300");
    assert_eq!(output, "125");
    assert_eq!(requests, "4");
}

// ===== AI Suggestion Service Tests =====

#[test]
fn ai_suggestion_meal_character_deserialize() {
    use fewd_lib::services::ai_suggestion_service::MealCharacter;

    let balanced: MealCharacter = serde_json::from_str(r#"{"type":"balanced"}"#).unwrap();
    assert!(matches!(balanced, MealCharacter::Balanced));

    let indulgent: MealCharacter = serde_json::from_str(r#"{"type":"indulgent"}"#).unwrap();
    assert!(matches!(indulgent, MealCharacter::Indulgent));

    let quick: MealCharacter = serde_json::from_str(r#"{"type":"quick"}"#).unwrap();
    assert!(matches!(quick, MealCharacter::Quick));

    let custom: MealCharacter =
        serde_json::from_str(r#"{"type":"custom","text":"high protein"}"#).unwrap();
    assert!(matches!(custom, MealCharacter::Custom { text } if text == "high protein"));
}

#[test]
fn ai_suggestion_build_system_prompt_contains_schema() {
    use fewd_lib::services::ai_suggestion_service::AiSuggestionService;

    let prompt = AiSuggestionService::build_system_prompt();
    assert!(prompt.contains("ai_suggested"));
    assert!(prompt.contains("ingredients"));
    assert!(prompt.contains("3-5"));
    assert!(prompt.contains("Return ONLY a valid JSON array"));
}

#[test]
fn ai_suggestion_build_user_message_includes_context() {
    use fewd_lib::services::ai_suggestion_service::{
        AiSuggestionService, MealCharacter, SuggestionContext,
    };

    let ctx = SuggestionContext {
        people: &[],
        person_options: &[],
        meal_type: "Dinner",
        character: &MealCharacter::Indulgent,
        meals: &[],
        recipes: &[],
        feedback: None,
        previous_suggestions: None,
    };
    let message = AiSuggestionService::build_user_message(&ctx);

    assert!(message.contains("Dinner"));
    assert!(message.contains("Indulgent"));
}

// --- Shopping List Serving Mismatch Tests ---

#[tokio::test]
async fn shopping_list_recipe_source_has_serving_info() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Tacos"))
        .await
        .unwrap();
    let person = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![PersonServingDto::Recipe {
            person_id: person.id,
            recipe_id: recipe.id,
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();

    assert!(!list.is_empty());
    for agg in &list {
        for source in &agg.items {
            assert_eq!(source.recipe_servings, Some(4));
            assert_eq!(source.person_servings, Some(1.0));
        }
    }
}

#[tokio::test]
async fn shopping_list_adhoc_source_has_no_serving_info() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Carol"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Snack,
        order_index: 3,
        servings: vec![PersonServingDto::Adhoc {
            person_id: person.id,
            adhoc_items: vec![IngredientDto {
                name: "apple".to_string(),
                prep: None,
                amount: IngredientAmountDto::Single { value: 1.0 },
                unit: "whole".to_string(),
                notes: None,
                or_alternative: None,
            }],
            notes: None,
        }],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();

    assert_eq!(list.len(), 1);
    assert!(list[0].items[0].recipe_servings.is_none());
    assert!(list[0].items[0].person_servings.is_none());
}

#[tokio::test]
async fn shopping_list_multiple_people_same_recipe() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Curry"))
        .await
        .unwrap();
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let bob = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();

    let meal_dto = CreateMealDto {
        date: "2025-06-10".to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings: vec![
            PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: recipe.id.clone(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            },
            PersonServingDto::Recipe {
                person_id: bob.id,
                recipe_id: recipe.id,
                servings_count: 1.5,
                notes: None,
                day_of_note: None,
            },
        ],
    };
    MealService::create(&db, meal_dto).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-15".to_string())
            .await
            .unwrap();

    // Sources from same meal+recipe are merged into one line
    for agg in &list {
        assert_eq!(agg.items.len(), 1);
        assert_eq!(agg.items[0].person_servings, Some(2.5)); // 1.0 + 1.5
        assert_eq!(agg.items[0].recipe_servings, Some(4));
    }
}

/// The load-bearing fewd-xez assertion: two recipes that share a purchasable
/// identity in `name` ("garlic") with different `prep` clauses ("minced",
/// "thinly sliced") MUST aggregate to a single shopping-list line keyed on
/// the bare name. The source breakdown still carries both contributions.
#[tokio::test]
async fn shopping_aggregates_same_name_different_prep() {
    let db = setup_db().await;

    let mut minced_recipe = test_recipe_dto("Minced Garlic Pasta");
    minced_recipe.servings = 4;
    minced_recipe.ingredients = vec![IngredientDto {
        name: "garlic".to_string(),
        prep: Some("minced".to_string()),
        amount: IngredientAmountDto::Single { value: 3.0 },
        unit: "cloves".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r1 = RecipeService::create(&db, minced_recipe).await.unwrap();

    let mut sliced_recipe = test_recipe_dto("Sliced Garlic Stir Fry");
    sliced_recipe.servings = 4;
    sliced_recipe.ingredients = vec![IngredientDto {
        name: "garlic".to_string(),
        prep: Some("thinly sliced".to_string()),
        amount: IngredientAmountDto::Single { value: 2.0 },
        unit: "cloves".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r2 = RecipeService::create(&db, sliced_recipe).await.unwrap();

    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-27".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id.clone(),
                recipe_id: r1.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-28".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: r2.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2026-04-27".to_string(), "2026-04-28".to_string())
            .await
            .unwrap();

    // The whole point of fewd-xez: ONE garlic line, not two.
    assert_eq!(
        list.len(),
        1,
        "expected single aggregated row, got {:?}",
        list
    );
    let garlic = &list[0];

    // Aggregated label drops the prep clause — name only.
    assert_eq!(garlic.ingredient_name.to_lowercase(), "garlic");
    assert!(
        !garlic.ingredient_name.contains(','),
        "aggregated name should not carry prep, got {:?}",
        garlic.ingredient_name
    );

    // Source breakdown preserves both meals (existing-behavior invariant).
    assert_eq!(garlic.items.len(), 2, "expected two source entries");

    // Total amount sums per-person-scaled contributions:
    //   recipe 1: 3 cloves at 4 servings, alice eats 1 → 0.75
    //   recipe 2: 2 cloves at 4 servings, alice eats 1 → 0.5
    //   total: 1.25
    match &garlic.total_amount {
        Some(IngredientAmountDto::Single { value }) => {
            assert!(
                (value - 1.25).abs() < 0.001,
                "expected 1.25 cloves, got {value}"
            );
        }
        other => panic!("expected Single total, got {:?}", other),
    }
    // Unit normalization: the aggregator canonicalizes plural→singular
    // ("cloves" → "clove") so different-cased / pluralized inputs aggregate.
    assert_eq!(garlic.total_unit.as_deref(), Some("clove"));
}

/// Strategy-A sanity guard: distinct purchasable names like
/// `"chicken breast"` vs. `"whole chicken"` MUST stay as separate
/// aggregation groups. We don't add a third `purchase_form` axis.
#[tokio::test]
async fn shopping_keeps_distinct_purchasable_names_separate() {
    let db = setup_db().await;

    let mut breast_recipe = test_recipe_dto("Stir Fry");
    breast_recipe.servings = 4;
    breast_recipe.ingredients = vec![IngredientDto {
        name: "chicken breast".to_string(),
        prep: None,
        amount: IngredientAmountDto::Single { value: 1.0 },
        unit: "lb".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r1 = RecipeService::create(&db, breast_recipe).await.unwrap();

    let mut whole_recipe = test_recipe_dto("Sunday Roast");
    whole_recipe.servings = 4;
    whole_recipe.ingredients = vec![IngredientDto {
        name: "whole chicken".to_string(),
        prep: None,
        amount: IngredientAmountDto::Single { value: 1.0 },
        unit: "whole".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r2 = RecipeService::create(&db, whole_recipe).await.unwrap();

    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-27".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id.clone(),
                recipe_id: r1.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-28".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: r2.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2026-04-27".to_string(), "2026-04-28".to_string())
            .await
            .unwrap();

    let names: Vec<String> = list.iter().map(|i| i.ingredient_name.clone()).collect();
    assert!(
        names.iter().any(|n| n == "chicken breast"),
        "expected separate 'chicken breast' line, got {:?}",
        names
    );
    assert!(
        names.iter().any(|n| n == "whole chicken"),
        "expected separate 'whole chicken' line, got {:?}",
        names
    );
}

/// Range amounts MUST survive same-name-different-prep aggregation without
/// collapsing to Single. The shopping aggregator's range arithmetic at
/// `shopping_service.rs::sum_ranges_*` operates on amount/unit only, but
/// this test pins the contract end-to-end: two recipes that share `name`
/// and differ on `prep`, both carrying Range amounts, aggregate to ONE row
/// whose `total_amount` is also a Range with summed bounds.
#[tokio::test]
async fn shopping_aggregates_range_amounts_across_prep_variants() {
    let db = setup_db().await;

    let mut minced_recipe = test_recipe_dto("Minced Garlic Pasta");
    minced_recipe.servings = 1;
    minced_recipe.ingredients = vec![IngredientDto {
        name: "garlic".to_string(),
        prep: Some("minced".to_string()),
        amount: IngredientAmountDto::Range { min: 2.0, max: 3.0 },
        unit: "cloves".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r1 = RecipeService::create(&db, minced_recipe).await.unwrap();

    let mut sliced_recipe = test_recipe_dto("Sliced Garlic Stir Fry");
    sliced_recipe.servings = 1;
    sliced_recipe.ingredients = vec![IngredientDto {
        name: "garlic".to_string(),
        prep: Some("thinly sliced".to_string()),
        amount: IngredientAmountDto::Range { min: 1.0, max: 2.0 },
        unit: "cloves".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let r2 = RecipeService::create(&db, sliced_recipe).await.unwrap();

    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    // servings_count = recipe.servings = 1 keeps the scaling factor 1.0 so
    // we can assert the raw Range bounds without arithmetic noise.
    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-27".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id.clone(),
                recipe_id: r1.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-04-28".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: r2.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2026-04-27".to_string(), "2026-04-28".to_string())
            .await
            .unwrap();

    assert_eq!(list.len(), 1, "expected one aggregated row, got {:?}", list);
    let garlic = &list[0];
    assert_eq!(garlic.items.len(), 2, "expected two source entries");

    match &garlic.total_amount {
        Some(IngredientAmountDto::Range { min, max }) => {
            // 2..3 + 1..2 = 3..5
            assert!((min - 3.0).abs() < 0.001, "expected min=3.0, got {min}");
            assert!((max - 5.0).abs() < 0.001, "expected max=5.0, got {max}");
        }
        other => panic!(
            "Range amounts MUST NOT collapse to Single during aggregation, \
             got {:?}",
            other
        ),
    }
}

// --- ShoppingService Pantry-Staple Split Tests ---

/// Empty range: both partitions are empty arrays, not Option/None.
#[tokio::test]
async fn shopping_split_empty_range() {
    let db = setup_db().await;
    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert!(split.items_to_buy.is_empty());
    assert!(split.pantry_staples_to_verify.is_empty());
}

/// Mixed recipe: some allowlisted staples, some real shopping items, some
/// small-unit-driven staples. Partition should land each in the right bucket.
#[tokio::test]
async fn shopping_split_partitions_staples_and_buys() {
    let db = setup_db().await;

    let mut recipe = test_recipe_dto("Mixed Pantry Test");
    recipe.servings = 1;
    recipe.ingredients = vec![
        // Real shopping items
        IngredientDto {
            name: "chicken breast".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "lb".to_string(),
            notes: None,
            or_alternative: None,
        },
        IngredientDto {
            name: "yellow onion".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "whole".to_string(),
            notes: None,
            or_alternative: None,
        },
        // Allowlisted staples in non-small units
        IngredientDto {
            name: "olive oil".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 0.25 },
            unit: "cup".to_string(),
            notes: None,
            or_alternative: None,
        },
        IngredientDto {
            name: "kosher salt".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "tsp".to_string(),
            notes: None,
            or_alternative: None,
        },
        // Small-unit staple with a name that's NOT in the allowlist —
        // proves Rule 1 (small unit) fires independently.
        IngredientDto {
            name: "ground sumac".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "tbsp".to_string(),
            notes: None,
            or_alternative: None,
        },
    ];
    let recipe = RecipeService::create(&db, recipe).await.unwrap();
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-05-03".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: recipe.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert_partition_contains(
        &split,
        &["chicken breast", "yellow onion"],
        &["olive oil", "kosher salt", "ground sumac"],
    );
}

/// All-staples recipe: items_to_buy is empty, all rows landed in the
/// pantry-verify list.
#[tokio::test]
async fn shopping_split_all_staples() {
    let db = setup_db().await;

    let mut recipe = test_recipe_dto("Spice Rub");
    recipe.servings = 1;
    recipe.ingredients = vec![
        IngredientDto {
            name: "smoked paprika".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "tbsp".to_string(),
            notes: None,
            or_alternative: None,
        },
        IngredientDto {
            name: "kosher salt".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "tsp".to_string(),
            notes: None,
            or_alternative: None,
        },
        IngredientDto {
            name: "garlic powder".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "tsp".to_string(),
            notes: None,
            or_alternative: None,
        },
    ];
    let recipe = RecipeService::create(&db, recipe).await.unwrap();
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-05-03".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: recipe.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert!(
        split.items_to_buy.is_empty(),
        "expected items_to_buy to be empty, got {:?}",
        split.items_to_buy
    );
    assert_eq!(split.pantry_staples_to_verify.len(), 3);
}

/// Invariant: per-source breakdown survives partition. A two-source
/// aggregate must keep both sources after going through split.
#[tokio::test]
async fn shopping_split_preserves_source_breakdown() {
    let db = setup_db().await;

    let mut recipe = test_recipe_dto("Two-Meal Chicken");
    recipe.servings = 1;
    recipe.ingredients = vec![IngredientDto {
        name: "chicken breast".to_string(),
        prep: None,
        amount: IngredientAmountDto::Single { value: 1.0 },
        unit: "lb".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let recipe = RecipeService::create(&db, recipe).await.unwrap();
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    // Two meals using the same recipe — produces two source entries on the
    // aggregated chicken breast row.
    for date in ["2026-05-03", "2026-05-04"] {
        MealService::create(
            &db,
            CreateMealDto {
                date: date.to_string(),
                meal_type: MealType::Dinner,
                order_index: 2,
                servings: vec![PersonServingDto::Recipe {
                    person_id: alice.id.clone(),
                    recipe_id: recipe.id.clone(),
                    servings_count: 1.0,
                    notes: None,
                    day_of_note: None,
                }],
            },
        )
        .await
        .unwrap();
    }

    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert_eq!(split.items_to_buy.len(), 1);
    let chicken = &split.items_to_buy[0];
    assert_eq!(chicken.ingredient_name, "chicken breast");
    assert_eq!(
        chicken.items.len(),
        2,
        "per-source breakdown must survive partition"
    );
}

/// Invariant: Range { min, max } amounts pass through the partition
/// without collapsing to Single.
#[tokio::test]
async fn shopping_split_preserves_range_amounts() {
    let db = setup_db().await;

    let mut recipe = test_recipe_dto("Range Chicken");
    recipe.servings = 1;
    recipe.ingredients = vec![IngredientDto {
        name: "chicken breast".to_string(),
        prep: None,
        amount: IngredientAmountDto::Range { min: 1.0, max: 2.0 },
        unit: "lb".to_string(),
        notes: None,
        or_alternative: None,
    }];
    let recipe = RecipeService::create(&db, recipe).await.unwrap();
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-05-03".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: alice.id,
                recipe_id: recipe.id,
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        },
    )
    .await
    .unwrap();

    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert_eq!(split.items_to_buy.len(), 1);
    match &split.items_to_buy[0].total_amount {
        Some(IngredientAmountDto::Range { min, max }) => {
            assert!((min - 1.0).abs() < 0.001);
            assert!((max - 2.0).abs() < 0.001);
        }
        other => panic!("Range amount must survive partition, got {:?}", other),
    }
}

fn assert_partition_contains(
    split: &ShoppingListSplitDto,
    expected_to_buy: &[&str],
    expected_staples: &[&str],
) {
    let to_buy_names: Vec<&str> = split
        .items_to_buy
        .iter()
        .map(|i| i.ingredient_name.as_str())
        .collect();
    let staple_names: Vec<&str> = split
        .pantry_staples_to_verify
        .iter()
        .map(|i| i.ingredient_name.as_str())
        .collect();

    for name in expected_to_buy {
        assert!(
            to_buy_names.contains(name),
            "expected items_to_buy to contain {name:?}, got {to_buy_names:?}"
        );
        assert!(
            !staple_names.contains(name),
            "expected staples NOT to contain {name:?}, got {staple_names:?}"
        );
    }
    for name in expected_staples {
        assert!(
            staple_names.contains(name),
            "expected staples to contain {name:?}, got {staple_names:?}"
        );
        assert!(
            !to_buy_names.contains(name),
            "expected items_to_buy NOT to contain {name:?}, got {to_buy_names:?}"
        );
    }
    assert_eq!(
        split.items_to_buy.len(),
        expected_to_buy.len(),
        "items_to_buy size mismatch: {to_buy_names:?}"
    );
    assert_eq!(
        split.pantry_staples_to_verify.len(),
        expected_staples.len(),
        "pantry_staples size mismatch: {staple_names:?}"
    );
    // Conservation invariant: every input row lands in exactly one bucket.
    assert_eq!(
        split.items_to_buy.len() + split.pantry_staples_to_verify.len(),
        expected_to_buy.len() + expected_staples.len(),
        "partition dropped or duplicated rows: to_buy={to_buy_names:?}, staples={staple_names:?}",
    );
}

/// Adhoc-served meals (one-off ingredients without a recipe) flow through
/// a different branch of the aggregator than recipe-served meals; this
/// pins that the partition still works for that path.
#[tokio::test]
async fn shopping_split_partitions_adhoc_items() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    MealService::create(
        &db,
        CreateMealDto {
            date: "2026-05-03".to_string(),
            meal_type: MealType::Breakfast,
            order_index: 0,
            servings: vec![PersonServingDto::Adhoc {
                person_id: alice.id,
                adhoc_items: vec![
                    IngredientDto {
                        name: "banana".to_string(),
                        prep: None,
                        amount: IngredientAmountDto::Single { value: 2.0 },
                        unit: "whole".to_string(),
                        notes: None,
                        or_alternative: None,
                    },
                    IngredientDto {
                        name: "olive oil".to_string(),
                        prep: None,
                        amount: IngredientAmountDto::Single { value: 1.0 },
                        unit: "tbsp".to_string(),
                        notes: None,
                        or_alternative: None,
                    },
                ],
                notes: None,
            }],
        },
    )
    .await
    .unwrap();

    let split = ShoppingService::get_shopping_list_split(
        &db,
        "2026-05-01".to_string(),
        "2026-05-07".to_string(),
    )
    .await
    .unwrap();

    assert_partition_contains(&split, &["banana"], &["olive oil"]);
}

// --- get_curated / search_filtered tests (fewd-0kk) ---

mod recipe_discovery {
    use super::*;
    use chrono::{DateTime, Duration, Utc};
    use fewd_lib::entities::recipe;
    use sea_orm::{ActiveModelTrait, ActiveValue};

    /// Build a recipe DTO with a specific ingredient list and tags so the
    /// filter tests can assert exclusion / inclusion behavior precisely.
    fn recipe_with(
        name: &str,
        ingredients: Vec<&str>,
        tags: Vec<&str>,
        total_minutes: Option<i32>,
    ) -> CreateRecipeDto {
        CreateRecipeDto {
            name: name.to_string(),
            description: None,
            source: "test".to_string(),
            source_url: None,
            parent_recipe_id: None,
            prep_time: None,
            cook_time: None,
            total_time: total_minutes.map(|m| TimeValueDto {
                value: m,
                unit: "minutes".to_string(),
            }),
            servings: 4,
            portion_size: None,
            instructions: "Cook.".into(),
            ingredients: ingredients
                .into_iter()
                .map(|n| IngredientDto {
                    name: n.to_string(),
                    prep: None,
                    amount: IngredientAmountDto::Single { value: 1.0 },
                    unit: "each".to_string(),
                    notes: None,
                    or_alternative: None,
                })
                .collect(),
            nutrition_per_serving: None,
            tags: tags.into_iter().map(str::to_string).collect(),
            notes: None,
            icon: None,
            keeps_days: None,
            freezer_friendly: None,
            make_ahead_notes: None,
        }
    }

    /// Patch fields the create DTO doesn't expose (`is_favorite`,
    /// `last_planned`, `rating`) so the curated/search tests can construct the
    /// scenarios they need without faking dates through the meal pipeline.
    async fn patch(
        db: &DatabaseConnection,
        id: &str,
        is_favorite: Option<bool>,
        last_planned: Option<DateTime<Utc>>,
        rating: Option<f64>,
    ) {
        let existing = recipe::Entity::find_by_id(id.to_string())
            .one(db)
            .await
            .unwrap()
            .unwrap();
        let mut active: recipe::ActiveModel = existing.into();
        if let Some(b) = is_favorite {
            active.is_favorite = ActiveValue::Set(b);
        }
        if let Some(dt) = last_planned {
            active.last_planned = ActiveValue::Set(Some(dt));
        }
        if let Some(r) = rating {
            active.rating = ActiveValue::Set(Some(r));
        }
        active.update(db).await.unwrap();
    }

    fn names(recipes: &[recipe::Model]) -> Vec<&str> {
        recipes.iter().map(|r| r.name.as_str()).collect()
    }

    // ── get_curated ─────────────────────────────────────────────────

    #[tokio::test]
    async fn curated_blends_favorites_then_recent_then_top_rated_and_dedupes() {
        let db = setup_db().await;

        let fav = RecipeService::create(&db, recipe_with("Fav Dish", vec![], vec![], None))
            .await
            .unwrap();
        let recent = RecipeService::create(&db, recipe_with("Recent Dish", vec![], vec![], None))
            .await
            .unwrap();
        let top_rated = RecipeService::create(&db, recipe_with("Top Rated", vec![], vec![], None))
            .await
            .unwrap();
        // Belongs to two buckets — must appear once and in the favorites slot.
        let fav_and_top =
            RecipeService::create(&db, recipe_with("Fav And Top", vec![], vec![], None))
                .await
                .unwrap();
        // Not in any bucket — must NOT appear.
        let _orphan = RecipeService::create(&db, recipe_with("Orphan", vec![], vec![], None))
            .await
            .unwrap();

        let now = Utc::now();
        patch(&db, &fav.id, Some(true), None, None).await;
        patch(&db, &recent.id, None, Some(now), None).await;
        patch(&db, &top_rated.id, None, None, Some(5.0)).await;
        patch(&db, &fav_and_top.id, Some(true), None, Some(4.0)).await;

        let curated = RecipeService::get_curated(&db).await.unwrap();
        let result_names = names(&curated);

        assert!(
            result_names.contains(&"Fav Dish"),
            "favorites must be included: {result_names:?}"
        );
        assert!(
            result_names.contains(&"Fav And Top"),
            "shared bucket recipe must appear: {result_names:?}"
        );
        assert!(
            result_names.contains(&"Recent Dish"),
            "recent must be included: {result_names:?}"
        );
        assert!(
            result_names.contains(&"Top Rated"),
            "top-rated must be included: {result_names:?}"
        );
        assert!(
            !result_names.contains(&"Orphan"),
            "non-bucket recipe must not appear: {result_names:?}"
        );

        // Dedup invariant: every id appears at most once even though
        // fav_and_top qualifies for two buckets.
        let unique: std::collections::HashSet<_> = curated.iter().map(|r| r.id.clone()).collect();
        assert_eq!(unique.len(), curated.len(), "duplicates leaked through");

        // Ordering: every favorite must precede every non-favorite.
        let last_fav = curated
            .iter()
            .rposition(|r| r.is_favorite)
            .expect("at least one favorite");
        let first_non_fav = curated.iter().position(|r| !r.is_favorite);
        if let Some(idx) = first_non_fav {
            assert!(
                last_fav < idx,
                "favorites must come before non-favorites: {result_names:?}"
            );
        }
    }

    #[tokio::test]
    async fn curated_caps_at_30_when_buckets_overflow() {
        let db = setup_db().await;
        // 0 favorites, 40 recent, 0 top-rated → expect 30.
        let now = Utc::now();
        for i in 0..40 {
            let r =
                RecipeService::create(&db, recipe_with(&format!("R{i:02}"), vec![], vec![], None))
                    .await
                    .unwrap();
            // Stagger dates so ORDER BY last_planned DESC is deterministic.
            let when = now - Duration::hours(i as i64);
            patch(&db, &r.id, None, Some(when), None).await;
        }

        let curated = RecipeService::get_curated(&db).await.unwrap();
        assert_eq!(curated.len(), 30, "soft cap of 30 must apply");
    }

    #[tokio::test]
    async fn curated_does_not_truncate_favorites_above_cap() {
        let db = setup_db().await;
        // 50 favorites — all must be returned (the user's explicit signal
        // takes precedence over the 30 cap).
        for i in 0..50 {
            let r = RecipeService::create(
                &db,
                recipe_with(&format!("Fav{i:02}"), vec![], vec![], None),
            )
            .await
            .unwrap();
            patch(&db, &r.id, Some(true), None, None).await;
        }

        let curated = RecipeService::get_curated(&db).await.unwrap();
        assert_eq!(
            curated.len(),
            50,
            "favorites must not be truncated even when above cap"
        );
        assert!(
            curated.iter().all(|r| r.is_favorite),
            "every returned recipe should be a favorite"
        );
    }

    #[tokio::test]
    async fn curated_returns_empty_for_empty_catalog() {
        let db = setup_db().await;
        let curated = RecipeService::get_curated(&db).await.unwrap();
        assert!(curated.is_empty());
    }

    // ── search_filtered ────────────────────────────────────────────

    #[tokio::test]
    async fn search_filtered_query_substring_on_name() {
        let db = setup_db().await;
        for n in ["Chicken Tacos", "Beef Stew", "Chicken Soup"] {
            RecipeService::create(&db, recipe_with(n, vec![], vec![], None))
                .await
                .unwrap();
        }

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                query: Some("Chicken".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Chicken Soup", "Chicken Tacos"]);
    }

    #[tokio::test]
    async fn search_filtered_tags_require_all_tags_case_insensitive() {
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with("Easy Dinner", vec![], vec!["dinner", "easy"], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Hard Dinner", vec![], vec!["dinner", "hard"], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Easy Lunch", vec![], vec!["lunch", "easy"], None),
        )
        .await
        .unwrap();

        // AND semantics: requiring both "dinner" AND "easy" matches only one.
        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["dinner".to_string(), "easy".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Easy Dinner"]);

        // Case-insensitive: stored "dinner" matches filter "DINNER" because
        // the service-layer caller lowercases. (Filters are pre-lowercased
        // by the handler; the service's LOWER(je.value) handles stored case.)
        let out_upper = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["dinner".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out_upper), vec!["Easy Dinner", "Hard Dinner"]);
    }

    #[tokio::test]
    async fn search_filtered_max_total_time_minutes_compares_normalized_column() {
        let db = setup_db().await;
        RecipeService::create(&db, recipe_with("Quick", vec![], vec![], Some(15)))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Medium", vec![], vec![], Some(30)))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Long", vec![], vec![], Some(90)))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Untimed", vec![], vec![], None))
            .await
            .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                max_total_time_minutes: Some(30),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // Untimed (NULL total_minutes) is excluded since `NULL <= 30` is
        // unknown / false.
        assert_eq!(names(&out), vec!["Medium", "Quick"]);
    }

    #[tokio::test]
    async fn search_filtered_max_total_time_normalizes_hour_authored_recipes() {
        // The fix this bead delivers: a recipe authored in hours must compare
        // by its real minute count, not its raw `value`.
        let db = setup_db().await;
        let mut two_hours = test_recipe_dto("TwoHours");
        two_hours.total_time = Some(TimeValueDto {
            value: 2,
            unit: "hours".to_string(),
        });
        RecipeService::create(&db, two_hours).await.unwrap();

        let mut one_hour = test_recipe_dto("OneHour");
        one_hour.total_time = Some(TimeValueDto {
            value: 1,
            unit: "hours".to_string(),
        });
        RecipeService::create(&db, one_hour).await.unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                max_total_time_minutes: Some(90),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // 1h = 60min ≤ 90 → matches; 2h = 120min > 90 → excluded. Under the old
        // `json_extract($.value)` clause both raw values (1, 2) were ≤ 90, so the
        // 2-hour recipe wrongly matched. This pins the unit normalization.
        assert_eq!(names(&out), vec!["OneHour"]);
    }

    #[tokio::test]
    async fn search_filtered_min_rating_excludes_unrated() {
        let db = setup_db().await;
        let four = RecipeService::create(&db, recipe_with("Four Star", vec![], vec![], None))
            .await
            .unwrap();
        let five = RecipeService::create(&db, recipe_with("Five Star", vec![], vec![], None))
            .await
            .unwrap();
        let _unrated = RecipeService::create(&db, recipe_with("Unrated", vec![], vec![], None))
            .await
            .unwrap();
        patch(&db, &four.id, None, None, Some(4.0)).await;
        patch(&db, &five.id, None, None, Some(5.0)).await;

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                min_rating: Some(4.5),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Five Star"]);
    }

    #[tokio::test]
    async fn search_filtered_is_favorite_filters_both_directions() {
        let db = setup_db().await;
        let fav = RecipeService::create(&db, recipe_with("Fav", vec![], vec![], None))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Plain", vec![], vec![], None))
            .await
            .unwrap();
        patch(&db, &fav.id, Some(true), None, None).await;

        let only_fav = RecipeService::search_filtered(
            &db,
            SearchFilters {
                is_favorite: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&only_fav), vec!["Fav"]);

        let only_non_fav = RecipeService::search_filtered(
            &db,
            SearchFilters {
                is_favorite: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&only_non_fav), vec!["Plain"]);
    }

    #[tokio::test]
    async fn search_filtered_unplanned_since_days_includes_never_planned() {
        let db = setup_db().await;
        let stale = RecipeService::create(&db, recipe_with("Stale", vec![], vec![], None))
            .await
            .unwrap();
        let fresh = RecipeService::create(&db, recipe_with("Fresh", vec![], vec![], None))
            .await
            .unwrap();
        let _never = RecipeService::create(&db, recipe_with("Never", vec![], vec![], None))
            .await
            .unwrap();

        let now = Utc::now();
        patch(&db, &stale.id, None, Some(now - Duration::days(60)), None).await;
        patch(&db, &fresh.id, None, Some(now - Duration::days(2)), None).await;

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                unplanned_since_days: Some(30),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Never", "Stale"]);
    }

    #[tokio::test]
    async fn search_filtered_excludes_for_persons_substring_matches_name_field() {
        let db = setup_db().await;
        // Only the `name` field is matched — `prep`, `unit`, and `notes`
        // must not trigger exclusion.
        RecipeService::create(&db, recipe_with("Olive Salad", vec!["olive"], vec![], None))
            .await
            .unwrap();
        // 'olive oil' is excluded by 'olive' — bead-documented false positive.
        RecipeService::create(
            &db,
            recipe_with("Pasta Aglio", vec!["olive oil", "garlic"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Beef Stew", vec!["beef", "carrot"], vec![], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["olive".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Beef Stew"]);
    }

    #[tokio::test]
    async fn search_filtered_excludes_only_match_ingredient_name_not_other_fields() {
        let db = setup_db().await;
        // "olives" appears only in `notes` / `unit` — NOT in any name. Filter
        // for "olives" should leave this recipe in the result set.
        let dto = CreateRecipeDto {
            name: "Decoy".to_string(),
            description: None,
            source: "test".to_string(),
            source_url: None,
            parent_recipe_id: None,
            prep_time: None,
            cook_time: None,
            total_time: None,
            servings: 4,
            portion_size: None,
            instructions: "Cook.".into(),
            ingredients: vec![IngredientDto {
                name: "tomato".to_string(),
                prep: Some("chopped, no olives please".to_string()),
                amount: IngredientAmountDto::Single { value: 2.0 },
                unit: "olives".to_string(), // bizarre but legal
                notes: Some("olives optional".to_string()),
                or_alternative: None,
            }],
            nutrition_per_serving: None,
            tags: vec![],
            notes: None,
            icon: None,
            keeps_days: None,
            freezer_friendly: None,
            make_ahead_notes: None,
        };
        RecipeService::create(&db, dto).await.unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["olives".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out),
            vec!["Decoy"],
            "excludes_for_persons must match the name field only — prep/unit/notes don't trigger"
        );
    }

    #[tokio::test]
    async fn search_filtered_combined_filters_compose_as_and() {
        let db = setup_db().await;
        let want = RecipeService::create(
            &db,
            recipe_with(
                "Quick Veggie",
                vec!["carrot", "celery"],
                vec!["dinner", "easy"],
                Some(20),
            ),
        )
        .await
        .unwrap();
        // Same tags but contains the disliked ingredient.
        RecipeService::create(
            &db,
            recipe_with(
                "Quick Olive",
                vec!["olive", "celery"],
                vec!["dinner", "easy"],
                Some(20),
            ),
        )
        .await
        .unwrap();
        // Same tags but exceeds the time limit.
        RecipeService::create(
            &db,
            recipe_with(
                "Slow Veggie",
                vec!["carrot"],
                vec!["dinner", "easy"],
                Some(120),
            ),
        )
        .await
        .unwrap();
        patch(&db, &want.id, Some(true), None, Some(5.0)).await;

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["dinner".to_string(), "easy".to_string()],
                max_total_time_minutes: Some(30),
                is_favorite: Some(true),
                min_rating: Some(4.0),
                excluded_ingredient_substrings: vec!["olive".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Quick Veggie"]);
    }

    #[tokio::test]
    async fn search_filtered_rejects_all_default_filters_as_caller_bug() {
        // Defense-in-depth: the handler should already have rejected via
        // SearchRecipesParams::validate_has_filter, but the service refuses
        // too so a future caller that forgets the validation gets a loud
        // error instead of an unbounded payload (which is exactly what
        // list_curated_recipes exists to replace).
        let db = setup_db().await;
        for n in ["A", "B", "C"] {
            RecipeService::create(&db, recipe_with(n, vec![], vec![], None))
                .await
                .unwrap();
        }
        let err = RecipeService::search_filtered(&db, SearchFilters::default())
            .await
            .unwrap_err();
        let msg = format!("{err}");
        assert!(
            msg.contains("validate_has_filter"),
            "error must point at the validator: {msg}"
        );
    }

    // ── case-insensitivity round-trip (filter side already lowercased,
    //    stored side may be Title-case as humans naturally type) ──────

    #[tokio::test]
    async fn search_filtered_tags_match_title_case_stored_data() {
        // Stored tags are Title-case ("Dinner", "EASY") but the handler
        // pre-lowercases the filter input. The SQL's LOWER(je.value) makes
        // this work end-to-end; without it, the recipe would be invisible
        // to a "dinner" filter. Earlier tests stored already-lowercased
        // data and would still pass if LOWER() were dropped — this one
        // wouldn't.
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with("Pot Roast", vec![], vec!["Dinner", "EASY"], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["dinner".to_string(), "easy".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Pot Roast"]);
    }

    #[tokio::test]
    async fn search_filtered_excludes_treats_percent_and_underscore_as_literal_chars() {
        // Regression: with the old `LIKE '%' || ? || '%'` filter, a dislike
        // string containing `%` or `_` would act as a SQL wildcard — `_`
        // would match any single character, `%` any sequence — so a dislike
        // of "_" alone would silently exclude every recipe with a 1+
        // character ingredient name (i.e. all of them). Switched to instr()
        // for true substring matching; this test proves the wildcards are
        // now treated literally.
        let db = setup_db().await;
        // "100% Pure Olive Oil" contains a literal '%'.
        // "a_b mix" contains a literal '_'.
        // "garlic" is a benign control.
        RecipeService::create(
            &db,
            recipe_with(
                "Marinade",
                vec!["100% Pure Olive Oil", "a_b mix", "garlic"],
                vec![],
                None,
            ),
        )
        .await
        .unwrap();

        // Dislike "_" with old LIKE would have matched everything; with
        // instr() it matches only ingredient names containing a literal
        // underscore. "garlic" has no underscore → recipe is excluded
        // because "a_b mix" does. Drop "a_b mix" from the recipe and
        // "_" should not exclude.
        let out_underscore = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["_".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_underscore),
            Vec::<&str>::new(),
            "dislike '_' should match the literal '_' in 'a_b mix' and exclude this recipe"
        );

        // A dislike that doesn't appear as a literal substring of any
        // ingredient name should NOT exclude. "%%" is the canonical
        // wildcard-trap pattern; under LIKE it matched everything.
        let out_double_percent = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["%%".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_double_percent),
            vec!["Marinade"],
            "dislike '%%' is not a literal substring of any name; recipe must remain"
        );

        // And `%` alone IS a literal substring of "100% Pure Olive Oil",
        // so it correctly excludes — same logic, opposite outcome.
        let out_single_percent = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["%".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_single_percent),
            Vec::<&str>::new(),
            "dislike '%' should match the literal '%' in '100% Pure Olive Oil'"
        );
    }

    #[tokio::test]
    async fn search_filtered_orders_by_slug_not_name_to_avoid_binary_collation_quirk() {
        // Regression: SQLite's default BINARY collation puts uppercase ASCII
        // before lowercase, so `ORDER BY name ASC` would interleave like
        // ["Apple", "Cherry", "banana"] instead of the intuitive
        // ["Apple", "banana", "Cherry"]. We sort by slug (always lowercase
        // by construction via slugify) to dodge the case-folding issue
        // entirely. This test would fail if someone "helpfully" reverted
        // search_filtered to order_by_asc(Name).
        let db = setup_db().await;
        // Mixed-case names; tag them all with "fruit" so we can pull them
        // back via search_filtered with a single tag filter.
        for n in ["Apple", "banana", "Cherry"] {
            RecipeService::create(&db, recipe_with(n, vec![], vec!["fruit"], None))
                .await
                .unwrap();
        }
        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["fruit".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // Slug-sorted: "apple" < "banana" < "cherry".
        assert_eq!(
            out.iter().map(|r| r.slug.as_str()).collect::<Vec<_>>(),
            vec!["apple", "banana", "cherry"]
        );
        // And the names round-trip in that slug-sorted order.
        assert_eq!(names(&out), vec!["Apple", "banana", "Cherry"]);
    }

    #[tokio::test]
    async fn search_filtered_excludes_match_title_case_ingredient_names() {
        // Same gap on the ingredient side: stored ingredients are likely
        // capitalized as users type them ("Olive Oil", "Garlic"). The
        // handler pre-lowercases the dislike substrings; the SQL's
        // LOWER(json_extract(...)) makes the comparison case-insensitive.
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with("Pasta Aglio", vec!["Olive Oil", "Garlic"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Beef Stew", vec!["Beef", "Carrot"], vec![], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                excluded_ingredient_substrings: vec!["olive".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Beef Stew"]);
    }

    // ── includes_ingredient_substrings (fewd-e7o) ───────────────────
    //
    // Symmetric twin of the exclude tests above. Where the exclude
    // filter says "recipe matches iff NO ingredient name contains the
    // substring," the include filter says "recipe matches iff some
    // ingredient name contains the substring." Multi-substring composes
    // as AND on both sides — different teaching shape per side (see the
    // multi_substring_and_semantics test).

    #[tokio::test]
    async fn search_filtered_includes_substring_matches_name_field() {
        let db = setup_db().await;
        RecipeService::create(&db, recipe_with("Olive Salad", vec!["olive"], vec![], None))
            .await
            .unwrap();
        // 'olive oil' matches by substring — the bead-documented
        // false-positive case, but lower-stakes for include.
        RecipeService::create(
            &db,
            recipe_with("Pasta Aglio", vec!["olive oil", "garlic"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Beef Stew", vec!["beef", "carrot"], vec![], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["olive".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Olive Salad", "Pasta Aglio"]);
    }

    #[tokio::test]
    async fn search_filtered_includes_only_match_ingredient_name_not_other_fields() {
        let db = setup_db().await;
        // "olives" appears only in `prep` / `unit` / `notes` — NOT in any
        // ingredient name. Including "olives" must NOT match this recipe.
        let dto = CreateRecipeDto {
            name: "Decoy".to_string(),
            description: None,
            source: "test".to_string(),
            source_url: None,
            parent_recipe_id: None,
            prep_time: None,
            cook_time: None,
            total_time: None,
            servings: 4,
            portion_size: None,
            instructions: "Cook.".into(),
            ingredients: vec![IngredientDto {
                name: "tomato".to_string(),
                prep: Some("chopped, with olives on the side".to_string()),
                amount: IngredientAmountDto::Single { value: 2.0 },
                unit: "olives".to_string(), // bizarre but legal
                notes: Some("olives optional".to_string()),
                or_alternative: None,
            }],
            nutrition_per_serving: None,
            tags: vec![],
            notes: None,
            icon: None,
            keeps_days: None,
            freezer_friendly: None,
            make_ahead_notes: None,
        };
        RecipeService::create(&db, dto).await.unwrap();
        // Control: a recipe that DOES have "olives" in an ingredient name
        // so we know the filter is doing real work, not just rejecting
        // every recipe.
        RecipeService::create(&db, recipe_with("Real", vec!["olives"], vec![], None))
            .await
            .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["olives".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out),
            vec!["Real"],
            "includes_ingredient_substrings must match the name field only — prep/unit/notes don't trigger"
        );
    }

    #[tokio::test]
    async fn search_filtered_includes_multi_substring_and_semantics() {
        // Bead-required: ["spam","cheese"] means "recipes with both
        // spam AND cheese," possibly in different ingredients.
        let db = setup_db().await;
        RecipeService::create(&db, recipe_with("Spam Only", vec!["spam"], vec![], None))
            .await
            .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Cheese Only", vec!["cheese"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Spam And Cheese", vec!["spam", "cheese"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(&db, recipe_with("Neither", vec!["tofu"], vec![], None))
            .await
            .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["spam".to_string(), "cheese".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Spam And Cheese"]);
    }

    #[tokio::test]
    async fn search_filtered_includes_combined_with_excludes_no_contradiction() {
        // include "spam" AND exclude "tofu" — recipes need spam AND not tofu.
        let db = setup_db().await;
        RecipeService::create(&db, recipe_with("Spam Only", vec!["spam"], vec![], None))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Tofu Only", vec!["tofu"], vec![], None))
            .await
            .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Spam And Tofu", vec!["spam", "tofu"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(&db, recipe_with("Neither", vec!["carrot"], vec![], None))
            .await
            .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["spam".to_string()],
                excluded_ingredient_substrings: vec!["tofu".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Spam Only"]);
    }

    #[tokio::test]
    async fn search_filtered_includes_treats_percent_and_underscore_as_literal_chars() {
        // Mirror of the exclude-side wildcard-trap regression: include
        // "%" / "_" must match only literal percent / underscore in
        // ingredient names, never act as SQL wildcards.
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with(
                "Marinade",
                vec!["100% Pure Olive Oil", "a_b mix", "garlic"],
                vec![],
                None,
            ),
        )
        .await
        .unwrap();
        RecipeService::create(&db, recipe_with("Plain", vec!["garlic"], vec![], None))
            .await
            .unwrap();

        // "%" is a literal substring of "100% Pure Olive Oil" → match.
        let out_percent = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["%".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_percent),
            vec!["Marinade"],
            "include '%' must match only the literal '%' in 'Marinade'; LIKE wildcards would have matched 'Plain' too"
        );

        // "_" is a literal substring of "a_b mix" → match.
        let out_underscore = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["_".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_underscore),
            vec!["Marinade"],
            "include '_' must match only the literal '_' in 'a_b mix'; LIKE wildcards would have matched any 1+ char name"
        );

        // "%%" is not a literal substring of any ingredient → no match.
        let out_double_percent = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["%%".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            names(&out_double_percent),
            Vec::<&str>::new(),
            "include '%%' is not a literal substring of any name; nothing must match"
        );
    }

    #[tokio::test]
    async fn search_filtered_includes_match_title_case_ingredient_names() {
        // Stored ingredients capitalized as users type them ("Olive Oil");
        // include substring is pre-lowercased by the handler. SQL's
        // LOWER(json_extract(...)) makes the match case-insensitive.
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with("Pasta Aglio", vec!["Olive Oil", "Garlic"], vec![], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Beef Stew", vec!["Beef", "Carrot"], vec![], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["olive".to_string()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Pasta Aglio"]);
    }

    #[tokio::test]
    async fn search_filtered_includes_no_match_returns_empty_not_error() {
        // Substring that appears in zero ingredient names must surface as
        // an empty Vec, not an error. The bead is explicit: "substring
        // matching zero ingredients in the catalog is a valid 'no results'
        // answer." A future refactor that errors instead would silently
        // break LLM recovery — the client would see a Tool failure for
        // what is actually a successful empty search.
        let db = setup_db().await;
        RecipeService::create(&db, recipe_with("Apple", vec!["apple"], vec![], None))
            .await
            .unwrap();
        RecipeService::create(&db, recipe_with("Banana", vec!["banana"], vec![], None))
            .await
            .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                included_ingredient_substrings: vec!["zzzzzz".to_string()],
                ..Default::default()
            },
        )
        .await
        .expect("no-match search must return Ok, not Err");
        assert!(
            out.is_empty(),
            "no-match search must return an empty Vec, got: {:?}",
            names(&out)
        );
    }

    #[tokio::test]
    async fn search_filtered_includes_empty_vec_is_noop() {
        // Bead-required: empty Vec on this axis must not change behavior.
        // Pair it with another filter so the call passes is_empty().
        let db = setup_db().await;
        RecipeService::create(
            &db,
            recipe_with("Apple", vec!["apple"], vec!["fruit"], None),
        )
        .await
        .unwrap();
        RecipeService::create(
            &db,
            recipe_with("Banana", vec!["banana"], vec!["fruit"], None),
        )
        .await
        .unwrap();

        let out = RecipeService::search_filtered(
            &db,
            SearchFilters {
                tags: vec!["fruit".to_string()],
                included_ingredient_substrings: vec![],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(names(&out), vec!["Apple", "Banana"]);
    }
}

#[tokio::test]
async fn template_from_meal_drops_day_of_note() {
    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        CreateMealDto {
            date: "2025-06-10".to_string(),
            meal_type: MealType::Dinner,
            order_index: 2,
            servings: vec![PersonServingDto::Recipe {
                person_id: person.id.clone(),
                recipe_id: recipe.id.clone(),
                servings_count: 1.0,
                notes: Some("extra cheese".to_string()),
                day_of_note: Some("Reheat two squares for 90 seconds".to_string()),
            }],
        },
    )
    .await
    .unwrap();
    assert!(meal.servings.contains("day_of_note"), "{}", meal.servings);

    let template = MealTemplateService::create_from_meal(&db, meal.id, "Pasta Night".to_string())
        .await
        .unwrap();

    // The note describes one day's prep, so a reusable template does not carry it.
    assert!(
        !template.servings.contains("day_of_note"),
        "{}",
        template.servings
    );
    let servings: Vec<PersonServingDto> = serde_json::from_str(&template.servings).unwrap();
    match &servings[0] {
        PersonServingDto::Recipe {
            notes, day_of_note, ..
        } => {
            assert_eq!(notes, &Some("extra cheese".to_string()));
            assert_eq!(day_of_note, &None);
        }
        other => panic!("expected a recipe serving, got {other:?}"),
    }
}

// --- Shopping guards: non-positive servings and deterministic output ---

fn recipe_serving(person_id: &str, recipe_id: &str, servings_count: f64) -> PersonServingDto {
    PersonServingDto::Recipe {
        person_id: person_id.to_string(),
        recipe_id: recipe_id.to_string(),
        servings_count,
        notes: None,
        day_of_note: None,
    }
}

fn dinner(date: &str, servings: Vec<PersonServingDto>) -> CreateMealDto {
    CreateMealDto {
        date: date.to_string(),
        meal_type: MealType::Dinner,
        order_index: 2,
        servings,
    }
}

fn amount_value(amount: &IngredientAmountDto) -> f64 {
    match amount {
        IngredientAmountDto::Single { value } => *value,
        IngredientAmountDto::Range { .. } => panic!("expected a single amount"),
    }
}

fn is_nonpositive_servings_count(err: &ServiceError) -> bool {
    matches!(
        err,
        ServiceError::Validation(ValidationError::NonPositiveServingsCount(_))
    )
}

// Writes the recipe row directly, so the test does not depend on whether
// `create` accepts the count.
async fn force_recipe_servings(db: &DatabaseConnection, recipe_id: &str, servings: i32) {
    use sea_orm::ActiveModelTrait;
    let recipe = RecipeService::get_by_id(db, recipe_id.to_string())
        .await
        .unwrap()
        .unwrap();
    let mut row = recipe.into_active_model();
    row.servings = Set(servings);
    row.update(db).await.unwrap();
}

#[tokio::test]
async fn recipe_create_rejects_nonpositive_servings_and_inserts_nothing() {
    let db = setup_db().await;
    for servings in [0, -1] {
        let mut dto = test_recipe_dto("Pasta");
        dto.servings = servings;
        let err = RecipeService::create(&db, dto).await.unwrap_err();
        assert!(
            matches!(
                err,
                ServiceError::Validation(ValidationError::NonPositiveServings(n)) if n == servings
            ),
            "{err:?}"
        );
    }
    assert!(RecipeService::get_all(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn shopping_list_scales_a_stored_zero_serving_recipe_as_one() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Broken Pasta"))
        .await
        .unwrap();
    force_recipe_servings(&db, &recipe.id, 0).await;
    MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("p1", &recipe.id, 1.0)]),
    )
    .await
    .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-11".to_string())
            .await
            .unwrap();

    assert_eq!(list.len(), 2);
    for (line, expected) in list.iter().zip([3.0, 2.0]) {
        let total = amount_value(line.total_amount.as_ref().unwrap());
        assert_eq!(total, expected, "{}", line.ingredient_name);
        assert_eq!(line.items.len(), 1);
        assert_eq!(amount_value(&line.items[0].amount), expected);
        assert_eq!(line.items[0].recipe_servings, Some(1));
    }

    let rounded = ShoppingService::get_shopping_list_rounded(
        &db,
        "2025-06-09".to_string(),
        "2025-06-11".to_string(),
    )
    .await
    .unwrap();
    for item in &rounded {
        let shopping = item.shopping.as_ref().unwrap();
        assert!(amount_value(&shopping.amount).is_finite());
    }
}

#[tokio::test]
async fn shopping_list_skips_a_stored_nonpositive_servings_count() {
    use sea_orm::ActiveModelTrait;
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![
                recipe_serving("alice", &recipe.id, 1.0),
                recipe_serving("bob", &recipe.id, 1.0),
                recipe_serving("carol", &recipe.id, 1.0),
            ],
        ),
    )
    .await
    .unwrap();

    // The row is written directly, because meal writes reject these counts.
    let bad = vec![
        recipe_serving("alice", &recipe.id, 1.0),
        recipe_serving("bob", &recipe.id, 0.0),
        recipe_serving("carol", &recipe.id, -1.0),
    ];
    let mut row = meal.clone().into_active_model();
    row.servings = Set(serde_json::to_string(&bad).unwrap());
    row.update(&db).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-11".to_string())
            .await
            .unwrap();
    assert_eq!(list.len(), 2);
    for (line, expected) in list.iter().zip([0.75, 0.5]) {
        assert_eq!(line.items.len(), 1, "{}", line.ingredient_name);
        assert_eq!(line.items[0].person_servings, Some(1.0));
        assert_eq!(amount_value(&line.items[0].amount), expected);
        assert_eq!(amount_value(line.total_amount.as_ref().unwrap()), expected);
    }

    let all_bad = vec![
        recipe_serving("bob", &recipe.id, 0.0),
        recipe_serving("carol", &recipe.id, -1.0),
    ];
    let mut row = meal.into_active_model();
    row.servings = Set(serde_json::to_string(&all_bad).unwrap());
    row.update(&db).await.unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-11".to_string())
            .await
            .unwrap();
    assert!(list.is_empty(), "{list:?}");
}

#[tokio::test]
async fn shopping_list_sources_and_name_follow_meal_order() {
    let db = setup_db().await;
    let adhoc = |name: &str, value: f64, unit: &str| PersonServingDto::Adhoc {
        person_id: "p1".to_string(),
        adhoc_items: vec![IngredientDto {
            name: name.to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value },
            unit: unit.to_string(),
            notes: None,
            or_alternative: None,
        }],
        notes: None,
    };
    // The later meal is created first, so creation order differs from
    // meal order.
    MealService::create(&db, dinner("2025-06-11", vec![adhoc("flour", 1.0, "tbsp")]))
        .await
        .unwrap();
    MealService::create(&db, dinner("2025-06-10", vec![adhoc("Flour", 2.0, "cup")]))
        .await
        .unwrap();

    // Each call groups through fresh HashMaps with random hash keys, so
    // repeating it makes an order that only holds by chance fail.
    for _ in 0..32 {
        let list = ShoppingService::get_shopping_list(
            &db,
            "2025-06-09".to_string(),
            "2025-06-12".to_string(),
        )
        .await
        .unwrap();
        assert_eq!(list.len(), 1);
        let line = &list[0];
        assert_eq!(line.ingredient_name, "Flour");
        let sources: Vec<(&str, f64, &str)> = line
            .items
            .iter()
            .map(|s| {
                (
                    s.meal_date.as_str(),
                    amount_value(&s.amount),
                    s.unit.as_str(),
                )
            })
            .collect();
        assert_eq!(
            sources,
            [("2025-06-10", 2.0, "cup"), ("2025-06-11", 1.0, "tbsp")]
        );
        assert_eq!(line.total_unit.as_deref(), Some("cup"));
        assert_eq!(amount_value(line.total_amount.as_ref().unwrap()), 2.06);
    }
}

#[tokio::test]
async fn meal_create_rejects_nonpositive_servings_count_and_inserts_nothing() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    for count in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let dto = dinner(
            "2025-06-10",
            vec![
                recipe_serving("alice", &recipe.id, 1.0),
                recipe_serving("bob", &recipe.id, count),
            ],
        );
        let err = MealService::create(&db, dto).await.unwrap_err();
        assert!(is_nonpositive_servings_count(&err), "{count}: {err:?}");
    }

    let meals = MealService::get_all_for_date_range(
        &db,
        "2025-06-01".to_string(),
        "2025-06-30".to_string(),
    )
    .await
    .unwrap();
    assert!(meals.is_empty());
    let recipe = RecipeService::get_by_id(&db, recipe.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(recipe.times_planned, 0);
}

#[tokio::test]
async fn meal_create_accepts_a_half_portion() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 0.5)]),
    )
    .await
    .unwrap();
    let stored: Vec<PersonServingDto> = serde_json::from_str(&meal.servings).unwrap();
    assert!(matches!(
        stored[0],
        PersonServingDto::Recipe { servings_count, .. } if servings_count == 0.5
    ));
}

#[tokio::test]
async fn meal_update_rejects_nonpositive_servings_count_and_leaves_row_unchanged() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 1.0)]),
    )
    .await
    .unwrap();

    for count in [0.0, -1.0] {
        let update = fewd_lib::dto::UpdateMealDto {
            date: Some("2025-06-12".to_string()),
            meal_type: None,
            order_index: None,
            servings: Some(vec![recipe_serving("alice", &recipe.id, count)]),
        };
        let err = MealService::update(&db, meal.id.clone(), update)
            .await
            .unwrap_err();
        assert!(is_nonpositive_servings_count(&err), "{count}: {err:?}");
    }

    let stored = MealService::get_by_id(&db, meal.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.servings, meal.servings);
    assert_eq!(stored.date, meal.date);
}

#[tokio::test]
async fn meal_template_writes_reject_nonpositive_servings_count() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let template_dto = |count: f64| CreateMealTemplateDto {
        name: "Weeknight Pasta".to_string(),
        meal_type: MealType::Dinner,
        servings: vec![recipe_serving("alice", &recipe.id, count)],
    };

    for count in [0.0, -1.0] {
        let err = MealTemplateService::create(&db, template_dto(count))
            .await
            .unwrap_err();
        assert!(is_nonpositive_servings_count(&err), "{count}: {err:?}");
    }
    assert!(MealTemplateService::get_all(&db).await.unwrap().is_empty());

    let template = MealTemplateService::create(&db, template_dto(0.5))
        .await
        .unwrap();
    for count in [0.0, -1.0] {
        let update = fewd_lib::dto::UpdateMealTemplateDto {
            name: Some("Renamed".to_string()),
            meal_type: None,
            servings: Some(vec![recipe_serving("alice", &recipe.id, count)]),
        };
        let err = MealTemplateService::update(&db, template.id.clone(), update)
            .await
            .unwrap_err();
        assert!(is_nonpositive_servings_count(&err), "{count}: {err:?}");
    }
    let all = MealTemplateService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Weeknight Pasta");
    assert_eq!(all[0].servings, template.servings);
}

#[tokio::test]
async fn meal_writes_reject_a_malformed_date_before_touching_usage_counters() {
    let db = setup_db().await;
    let pasta = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let curry = RecipeService::create(&db, test_recipe_dto("Curry"))
        .await
        .unwrap();

    let mut bad_create = dinner("2025-06-10", vec![recipe_serving("alice", &pasta.id, 1.0)]);
    bad_create.date = "06/10/2025".to_string();
    let err = MealService::create(&db, bad_create).await.unwrap_err();
    assert!(
        matches!(err, ServiceError::Validation(ValidationError::InvalidDate(ref d)) if d == "06/10/2025"),
        "{err:?}"
    );

    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &pasta.id, 1.0)]),
    )
    .await
    .unwrap();
    let update = fewd_lib::dto::UpdateMealDto {
        date: Some("2025-13-40".to_string()),
        meal_type: None,
        order_index: None,
        servings: Some(vec![recipe_serving("alice", &curry.id, 1.0)]),
    };
    let err = MealService::update(&db, meal.id.clone(), update)
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ServiceError::Validation(ValidationError::InvalidDate(_))
        ),
        "{err:?}"
    );

    let times_planned = |id: String| {
        let db = db.clone();
        async move {
            RecipeService::get_by_id(&db, id)
                .await
                .unwrap()
                .unwrap()
                .times_planned
        }
    };
    assert_eq!(times_planned(pasta.id).await, 1);
    assert_eq!(times_planned(curry.id).await, 0);
    let stored = MealService::get_by_id(&db, meal.id).await.unwrap().unwrap();
    assert_eq!(stored.servings, meal.servings);
}

#[tokio::test]
async fn meal_template_from_meal_rejects_a_stored_nonpositive_servings_count() {
    use sea_orm::ActiveModelTrait;
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 1.0)]),
    )
    .await
    .unwrap();
    // The row is written directly, because meal writes reject this count.
    let mut row = meal.clone().into_active_model();
    row.servings = Set(serde_json::to_string(&[recipe_serving("alice", &recipe.id, 0.0)]).unwrap());
    row.update(&db).await.unwrap();

    let err =
        MealTemplateService::create_from_meal(&db, meal.id.clone(), "Pasta Night".to_string())
            .await
            .unwrap_err();
    assert!(
        matches!(
            &err,
            ServiceError::Validation(ValidationError::StoredServingsCount { meal_id, count })
                if *meal_id == meal.id && *count == 0.0
        ),
        "{err:?}"
    );
    assert!(err.to_string().contains("Edit the meal"), "{err}");
    assert!(MealTemplateService::get_all(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn shopping_list_orders_meals_in_one_slot_by_creation() {
    let db = setup_db().await;
    let adhoc = |name: &str| PersonServingDto::Adhoc {
        person_id: "p1".to_string(),
        adhoc_items: vec![IngredientDto {
            name: name.to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value: 1.0 },
            unit: "cup".to_string(),
            notes: None,
            or_alternative: None,
        }],
        notes: None,
    };
    let first = MealService::create(&db, dinner("2025-06-10", vec![adhoc("Flour")]))
        .await
        .unwrap();
    let second = MealService::create(&db, dinner("2025-06-10", vec![adhoc("flour")]))
        .await
        .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-11".to_string())
            .await
            .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].ingredient_name, "Flour");
    let meal_ids: Vec<&str> = list[0].items.iter().map(|s| s.meal_id.as_str()).collect();
    assert_eq!(meal_ids, [first.id.as_str(), second.id.as_str()]);
}

#[tokio::test]
async fn shopping_list_converts_one_meals_items_in_different_units() {
    let db = setup_db().await;
    let adhoc = |person: &str, value: f64, unit: &str| PersonServingDto::Adhoc {
        person_id: person.to_string(),
        adhoc_items: vec![IngredientDto {
            name: "flour".to_string(),
            prep: None,
            amount: IngredientAmountDto::Single { value },
            unit: unit.to_string(),
            notes: None,
            or_alternative: None,
        }],
        notes: None,
    };
    MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![adhoc("alice", 2.0, "cup"), adhoc("bob", 1.0, "tbsp")],
        ),
    )
    .await
    .unwrap();

    let list =
        ShoppingService::get_shopping_list(&db, "2025-06-09".to_string(), "2025-06-11".to_string())
            .await
            .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].items.len(), 2);
    assert_eq!(list[0].total_unit.as_deref(), Some("cup"));
    assert_eq!(amount_value(list[0].total_amount.as_ref().unwrap()), 2.06);
}

// --- Write normalization: names, tags, and ingredient names ---

fn named_ingredient(name: &str) -> IngredientDto {
    IngredientDto {
        name: name.to_string(),
        prep: None,
        amount: IngredientAmountDto::Single { value: 1.0 },
        unit: "cup".to_string(),
        notes: None,
        or_alternative: None,
    }
}

fn with_alternative(name: &str, alternative: &str) -> IngredientDto {
    IngredientDto {
        or_alternative: Some(Box::new(named_ingredient(alternative))),
        ..named_ingredient(name)
    }
}

fn stored_names(json: &str) -> Vec<(String, Option<String>)> {
    stored_ingredients(json)
        .into_iter()
        .map(|i| (i.name, i.or_alternative.map(|alt| alt.name)))
        .collect()
}

fn test_drink_dto(name: &str) -> fewd_lib::dto::CreateDrinkRecipeDto {
    fewd_lib::dto::CreateDrinkRecipeDto {
        name: name.to_string(),
        description: None,
        source: "manual".to_string(),
        source_url: None,
        servings: 1,
        instructions: "Shake".to_string(),
        ingredients: vec![named_ingredient("rum")],
        technique: None,
        glassware: None,
        garnish: None,
        tags: vec![],
        notes: None,
        icon: None,
        is_non_alcoholic: None,
    }
}

// The drink update DTO has no `Default`, so tests build it from JSON.
fn drink_update(body: serde_json::Value) -> fewd_lib::dto::UpdateDrinkRecipeDto {
    serde_json::from_value(body).unwrap()
}

fn adhoc_serving(items: Vec<IngredientDto>) -> PersonServingDto {
    PersonServingDto::Adhoc {
        person_id: "p1".to_string(),
        adhoc_items: items,
        notes: None,
    }
}

fn validation_message(err: &ServiceError) -> String {
    match err {
        ServiceError::Validation(e) => e.to_string(),
        ServiceError::Database(e) => panic!("expected a validation error, got {e}"),
    }
}

#[tokio::test]
async fn recipe_name_is_trimmed_on_create_and_update() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("  Chicken Bowls  "))
        .await
        .unwrap();
    assert_eq!(recipe.name, "Chicken Bowls");
    assert_eq!(recipe.slug, "chicken-bowls");

    let updated = RecipeService::update(
        &db,
        recipe.id,
        UpdateRecipeDto {
            name: Some("\tTacos ".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "Tacos");
}

#[tokio::test]
async fn recipe_blank_name_is_rejected_on_create_and_update() {
    let db = setup_db().await;
    let err = RecipeService::create(&db, test_recipe_dto("   "))
        .await
        .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
    assert!(RecipeService::get_all(&db).await.unwrap().is_empty());

    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let err = RecipeService::update(
        &db,
        recipe.id.clone(),
        UpdateRecipeDto {
            name: Some(" \n".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
    let stored = RecipeService::get_by_id(&db, recipe.id).await.unwrap();
    assert_eq!(stored.unwrap().name, "Pasta");
}

#[tokio::test]
async fn recipe_blank_name_is_reported_before_nonpositive_servings() {
    // The MCP converter checks the name first, so both surfaces report the
    // same field for an input that breaks both rules.
    let db = setup_db().await;
    let err = RecipeService::create(
        &db,
        CreateRecipeDto {
            servings: 0,
            ..test_recipe_dto(" ")
        },
    )
    .await
    .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
}

#[tokio::test]
async fn recipe_blank_ingredient_name_is_rejected_by_number() {
    let db = setup_db().await;
    let err = RecipeService::create(
        &db,
        CreateRecipeDto {
            ingredients: vec![named_ingredient("garlic"), named_ingredient("  ")],
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap_err();
    let message = validation_message(&err);
    assert!(message.starts_with("ingredients[2].name"), "{message}");

    let err = RecipeService::create(
        &db,
        CreateRecipeDto {
            ingredients: vec![with_alternative("butter", "")],
            ..test_recipe_dto("Pasta")
        },
    )
    .await
    .unwrap_err();
    let message = validation_message(&err);
    assert!(
        message.starts_with("ingredients[1].or_alternative.name"),
        "{message}"
    );
    assert!(RecipeService::get_all(&db).await.unwrap().is_empty());

    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let err = RecipeService::update(
        &db,
        recipe.id.clone(),
        UpdateRecipeDto {
            ingredients: Some(vec![named_ingredient("\t")]),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    let message = validation_message(&err);
    assert!(message.starts_with("ingredients[1].name"), "{message}");
    let stored = RecipeService::get_by_id(&db, recipe.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored_ingredients(&stored.ingredients).len(), 2);
}

#[tokio::test]
async fn recipe_update_reports_a_blank_ingredient_before_a_missing_row() {
    let db = setup_db().await;
    let err = RecipeService::update(
        &db,
        "no-such-recipe".to_string(),
        UpdateRecipeDto {
            ingredients: Some(vec![named_ingredient("")]),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(
        validation_message(&err).starts_with("ingredients[1].name"),
        "{err}"
    );
}

#[tokio::test]
async fn recipe_ingredient_names_are_trimmed_on_create_and_update() {
    let db = setup_db().await;
    let recipe = RecipeService::create(
        &db,
        CreateRecipeDto {
            ingredients: vec![
                named_ingredient(" garlic "),
                with_alternative("basil\t", "  parsley"),
            ],
            ..test_recipe_dto("Pesto")
        },
    )
    .await
    .unwrap();
    assert_eq!(
        stored_names(&recipe.ingredients),
        vec![
            ("garlic".to_string(), None),
            ("basil".to_string(), Some("parsley".to_string())),
        ]
    );

    let updated = RecipeService::update(
        &db,
        recipe.id,
        UpdateRecipeDto {
            ingredients: Some(vec![named_ingredient("  pine nuts ")]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        stored_names(&updated.ingredients),
        vec![("pine nuts".to_string(), None)]
    );
}

#[tokio::test]
async fn drink_tags_and_name_are_trimmed_on_create_and_update() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    let drink = DrinkRecipeService::create(
        &db,
        fewd_lib::dto::CreateDrinkRecipeDto {
            tags: vec![" tiki ".to_string(), String::new(), "Rum".to_string()],
            ..test_drink_dto(" Mai Tai ")
        },
    )
    .await
    .unwrap();
    assert_eq!(drink.name, "Mai Tai");
    assert_eq!(drink.slug, "mai-tai");
    let tags: Vec<String> = serde_json::from_str(&drink.tags).unwrap();
    assert_eq!(tags, vec!["tiki", "Rum"]);

    let updated = DrinkRecipeService::update(
        &db,
        drink.id,
        drink_update(serde_json::json!({"name": "\tZombie\n", "tags": ["  strong", " "]})),
    )
    .await
    .unwrap();
    assert_eq!(updated.name, "Zombie");
    let tags: Vec<String> = serde_json::from_str(&updated.tags).unwrap();
    assert_eq!(tags, vec!["strong"]);
}

#[tokio::test]
async fn drink_blank_name_is_rejected_on_create_and_update() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    let err = DrinkRecipeService::create(&db, test_drink_dto("  "))
        .await
        .unwrap_err();
    assert!(err.to_string().starts_with("name"), "{err}");
    assert!(DrinkRecipeService::get_all(&db).await.unwrap().is_empty());

    let drink = DrinkRecipeService::create(&db, test_drink_dto("Negroni"))
        .await
        .unwrap();
    let err = DrinkRecipeService::update(
        &db,
        drink.id.clone(),
        drink_update(serde_json::json!({"name": ""})),
    )
    .await
    .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
    let stored = DrinkRecipeService::get_by_id(&db, drink.id).await.unwrap();
    assert_eq!(stored.unwrap().name, "Negroni");
}

#[tokio::test]
async fn drink_blank_ingredient_name_is_rejected_by_number() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    let err = DrinkRecipeService::create(
        &db,
        fewd_lib::dto::CreateDrinkRecipeDto {
            ingredients: vec![named_ingredient("rum"), with_alternative("lime", " ")],
            ..test_drink_dto("Daiquiri")
        },
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string()
            .starts_with("ingredients[2].or_alternative.name"),
        "{err}"
    );
    assert!(DrinkRecipeService::get_all(&db).await.unwrap().is_empty());

    let drink = DrinkRecipeService::create(&db, test_drink_dto("Daiquiri"))
        .await
        .unwrap();
    let err = DrinkRecipeService::update(
        &db,
        drink.id,
        drink_update(serde_json::json!({
            "ingredients": [named_ingredient("rum"), named_ingredient("")],
        })),
    )
    .await
    .unwrap_err();
    assert!(
        validation_message(&err).starts_with("ingredients[2].name"),
        "{err}"
    );
}

#[tokio::test]
async fn drink_ingredient_names_are_trimmed_on_create_and_update() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    let drink = DrinkRecipeService::create(
        &db,
        fewd_lib::dto::CreateDrinkRecipeDto {
            ingredients: vec![with_alternative(" lime juice", "lemon juice ")],
            ..test_drink_dto("Daiquiri")
        },
    )
    .await
    .unwrap();
    assert_eq!(
        stored_names(&drink.ingredients),
        vec![("lime juice".to_string(), Some("lemon juice".to_string()))]
    );

    let updated = DrinkRecipeService::update(
        &db,
        drink.id,
        drink_update(serde_json::json!({"ingredients": [named_ingredient("  white rum  ")]})),
    )
    .await
    .unwrap();
    assert_eq!(
        stored_names(&updated.ingredients),
        vec![("white rum".to_string(), None)]
    );
}

#[tokio::test]
async fn meal_adhoc_item_names_are_trimmed_and_blank_ones_rejected() {
    let db = setup_db().await;
    let meal = MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![adhoc_serving(vec![with_alternative(" bread ", " rolls")])],
        ),
    )
    .await
    .unwrap();
    let servings: Vec<PersonServingDto> = serde_json::from_str(&meal.servings).unwrap();
    let PersonServingDto::Adhoc { adhoc_items, .. } = &servings[0] else {
        panic!("expected an ad-hoc serving");
    };
    assert_eq!(adhoc_items[0].name, "bread");
    assert_eq!(
        adhoc_items[0].or_alternative.as_ref().unwrap().name,
        "rolls"
    );

    let blank_second_item = || {
        vec![
            recipe_serving("p1", "r1", 1.0),
            adhoc_serving(vec![named_ingredient("butter"), named_ingredient(" ")]),
        ]
    };
    let err = MealService::create(&db, dinner("2025-06-11", blank_second_item()))
        .await
        .unwrap_err();
    let message = validation_message(&err);
    assert!(
        message.starts_with("servings[2].adhoc_items[2].name"),
        "{message}"
    );

    let err = MealService::update(
        &db,
        meal.id.clone(),
        fewd_lib::dto::UpdateMealDto {
            date: None,
            meal_type: None,
            order_index: None,
            servings: Some(blank_second_item()),
        },
    )
    .await
    .unwrap_err();
    let message = validation_message(&err);
    assert!(
        message.starts_with("servings[2].adhoc_items[2].name"),
        "{message}"
    );
    let stored = MealService::get_by_id(&db, meal.id).await.unwrap().unwrap();
    assert_eq!(stored.servings, meal.servings);
}

#[tokio::test]
async fn meal_template_names_are_trimmed_and_blank_ones_rejected() {
    let db = setup_db().await;
    let template_dto = |name: &str, items: Vec<IngredientDto>| CreateMealTemplateDto {
        name: name.to_string(),
        meal_type: MealType::Breakfast,
        servings: vec![adhoc_serving(items)],
    };
    let template = MealTemplateService::create(
        &db,
        template_dto(" Quick Brekkie ", vec![named_ingredient(" toast ")]),
    )
    .await
    .unwrap();
    assert_eq!(template.name, "Quick Brekkie");
    let servings: Vec<PersonServingDto> = serde_json::from_str(&template.servings).unwrap();
    let PersonServingDto::Adhoc { adhoc_items, .. } = &servings[0] else {
        panic!("expected an ad-hoc serving");
    };
    assert_eq!(adhoc_items[0].name, "toast");

    let err = MealTemplateService::create(&db, template_dto("  ", vec![named_ingredient("toast")]))
        .await
        .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
    let err = MealTemplateService::create(&db, template_dto("Brekkie", vec![named_ingredient("")]))
        .await
        .unwrap_err();
    assert!(
        validation_message(&err).starts_with("servings[1].adhoc_items[1].name"),
        "{err}"
    );

    let renamed = MealTemplateService::update(
        &db,
        template.id.clone(),
        fewd_lib::dto::UpdateMealTemplateDto {
            name: Some("Sunday Brekkie\t".to_string()),
            meal_type: None,
            servings: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed.name, "Sunday Brekkie");
    let err = MealTemplateService::update(
        &db,
        template.id.clone(),
        fewd_lib::dto::UpdateMealTemplateDto {
            name: Some(" ".to_string()),
            meal_type: None,
            servings: None,
        },
    )
    .await
    .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");
    let err = MealTemplateService::update(
        &db,
        template.id,
        fewd_lib::dto::UpdateMealTemplateDto {
            name: None,
            meal_type: None,
            servings: Some(vec![adhoc_serving(vec![named_ingredient("\n")])]),
        },
    )
    .await
    .unwrap_err();
    assert!(
        validation_message(&err).starts_with("servings[1].adhoc_items[1].name"),
        "{err}"
    );
    let all = MealTemplateService::get_all(&db).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Sunday Brekkie");
}

#[tokio::test]
async fn meal_template_from_meal_trims_its_name_and_rejects_a_blank_one() {
    let db = setup_db().await;
    let meal = MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![adhoc_serving(vec![named_ingredient("bread")])],
        ),
    )
    .await
    .unwrap();
    let err = MealTemplateService::create_from_meal(&db, meal.id.clone(), "   ".to_string())
        .await
        .unwrap_err();
    assert!(validation_message(&err).starts_with("name"), "{err}");

    let template = MealTemplateService::create_from_meal(&db, meal.id, " Pasta Night ".to_string())
        .await
        .unwrap();
    assert_eq!(template.name, "Pasta Night");
}

#[test]
fn adapter_parse_response_drops_an_ingredient_with_no_name() {
    // The draft goes back to the web form, and saving it would fail on the
    // nameless row, so the row is dropped and a blank alternative cleared.
    let json = r#"{"name": "Test", "source": "x", "servings": 2, "instructions": "Do it",
        "tags": [],
        "ingredients": [
            {"name": "garlic", "amount": {"type": "single", "value": 1}, "unit": "clove", "notes": null},
            {"name": "  ", "amount": {"type": "single", "value": 2}, "unit": "cup", "notes": null},
            {"name": "basil", "amount": {"type": "single", "value": 1}, "unit": "cup", "notes": null,
             "or_alternative": {"name": "", "amount": {"type": "single", "value": 1}, "unit": "cup", "notes": null}}
        ]}"#;

    let result = RecipeAdapter::parse_response(json, "parent-1").unwrap();
    let names: Vec<(&str, bool)> = result
        .ingredients
        .iter()
        .map(|i| (i.name.as_str(), i.or_alternative.is_some()))
        .collect();
    assert_eq!(names, [("garlic", false), ("basil", false)]);
}

#[test]
fn suggestion_parse_response_drops_an_ingredient_with_no_name() {
    use fewd_lib::services::ai_suggestion_service::AiSuggestionService;
    let json = r#"[{"name": "Test", "source": "x", "servings": 2, "instructions": "Do it",
        "tags": [],
        "ingredients": [
            {"name": "", "amount": {"type": "single", "value": 2}, "unit": "cup", "notes": null},
            {"name": "rice", "amount": {"type": "single", "value": 1}, "unit": "cup", "notes": null}
        ]}]"#;

    let result = AiSuggestionService::parse_response(json).unwrap();
    let names: Vec<&str> = result[0]
        .ingredients
        .iter()
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(names, ["rice"]);
}

#[test]
fn cocktail_suggestion_parse_response_repairs_nameless_ingredients_and_servings() {
    // A suggestion is saved through drink create as the model returned it,
    // so a nameless row or a zero count would make the save fail.
    use fewd_lib::services::cocktail_suggestion_service::CocktailSuggestionService;
    let json = r#"[{"name": "Daiquiri", "servings": 0, "instructions": "Shake", "tags": [],
        "ingredients": [
            {"name": "rum", "amount": {"type": "single", "value": 2}, "unit": "oz", "notes": null,
             "or_alternative": {"name": " ", "amount": {"type": "single", "value": 2}, "unit": "oz", "notes": null}},
            {"name": "", "amount": {"type": "single", "value": 1}, "unit": "oz", "notes": null}
        ]}]"#;

    let result = CocktailSuggestionService::parse_response(json).unwrap();
    assert_eq!(result[0].servings, 1);
    let names: Vec<(&str, bool)> = result[0]
        .ingredients
        .iter()
        .map(|i| (i.name.as_str(), i.or_alternative.is_some()))
        .collect();
    assert_eq!(names, [("rum", false)]);
}

#[tokio::test]
async fn drink_writes_reject_nonpositive_servings() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    for servings in [0, -1] {
        let err = DrinkRecipeService::create(
            &db,
            fewd_lib::dto::CreateDrinkRecipeDto {
                servings,
                ..test_drink_dto("Negroni")
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().starts_with("servings"), "{servings}: {err}");
    }
    assert!(DrinkRecipeService::get_all(&db).await.unwrap().is_empty());

    let drink = DrinkRecipeService::create(&db, test_drink_dto("Negroni"))
        .await
        .unwrap();
    let err = DrinkRecipeService::update(
        &db,
        drink.id.clone(),
        drink_update(serde_json::json!({"servings": 0})),
    )
    .await
    .unwrap_err();
    assert!(validation_message(&err).starts_with("servings"), "{err}");
    let stored = DrinkRecipeService::get_by_id(&db, drink.id).await.unwrap();
    assert_eq!(stored.unwrap().servings, 1);
}

#[tokio::test]
async fn meal_template_from_meal_trims_stored_adhoc_items_and_rejects_a_blank_one() {
    // The stored meal row is written directly, so the test does not depend
    // on whether meal writes accept the names.
    let db = setup_db().await;
    let store = |meal: fewd_lib::entities::meal::Model, items: Vec<IngredientDto>| {
        let mut row = meal.into_active_model();
        row.servings = Set(serde_json::to_string(&vec![adhoc_serving(items)]).unwrap());
        row
    };
    let meal = MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![adhoc_serving(vec![named_ingredient("bread")])],
        ),
    )
    .await
    .unwrap();

    let padded = store(meal.clone(), vec![named_ingredient(" bread ")]);
    sea_orm::ActiveModelTrait::update(padded, &db)
        .await
        .unwrap();
    let template = MealTemplateService::create_from_meal(&db, meal.id.clone(), "Toast".to_string())
        .await
        .unwrap();
    let servings: Vec<PersonServingDto> = serde_json::from_str(&template.servings).unwrap();
    let PersonServingDto::Adhoc { adhoc_items, .. } = &servings[0] else {
        panic!("expected an ad-hoc serving");
    };
    assert_eq!(adhoc_items[0].name, "bread");

    let blank = store(meal.clone(), vec![named_ingredient(" ")]);
    sea_orm::ActiveModelTrait::update(blank, &db).await.unwrap();
    let err = MealTemplateService::create_from_meal(&db, meal.id, "Toast".to_string())
        .await
        .unwrap_err();
    assert!(
        validation_message(&err).starts_with("servings[1].adhoc_items[1].name"),
        "{err}"
    );
    assert_eq!(MealTemplateService::get_all(&db).await.unwrap().len(), 1);
}

// --- Multi-row write atomicity ---

// Installs a trigger that aborts every statement it matches, so a test can
// make one write inside a service call fail on demand. `when` is the trigger's
// event clause, such as "BEFORE UPDATE ON recipes".
async fn fail_writes(db: &DatabaseConnection, name: &str, when: &str) {
    use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
    db.execute(Statement::from_string(
        DatabaseBackend::Sqlite,
        format!("CREATE TRIGGER {name} {when} BEGIN SELECT RAISE(ABORT, 'forced failure'); END"),
    ))
    .await
    .unwrap();
}

async fn drop_trigger(db: &DatabaseConnection, name: &str) {
    use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
    db.execute(Statement::from_string(
        DatabaseBackend::Sqlite,
        format!("DROP TRIGGER {name}"),
    ))
    .await
    .unwrap();
}

async fn recipe_row(db: &DatabaseConnection, id: &str) -> fewd_lib::entities::recipe::Model {
    RecipeService::get_by_id(db, id.to_string())
        .await
        .unwrap()
        .unwrap()
}

fn servings_update(servings: Vec<PersonServingDto>) -> fewd_lib::dto::UpdateMealDto {
    fewd_lib::dto::UpdateMealDto {
        date: None,
        meal_type: None,
        order_index: None,
        servings: Some(servings),
    }
}

#[tokio::test]
async fn meal_create_rolls_back_when_counter_write_fails() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    fail_writes(&db, "fail_recipe_update", "BEFORE UPDATE ON recipes").await;

    MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 1.0)]),
    )
    .await
    .unwrap_err();

    let meals = MealService::get_all_for_date_range(&db, "2025-06-01".into(), "2025-06-30".into())
        .await
        .unwrap();
    assert!(meals.is_empty(), "{meals:?}");
    let stored = recipe_row(&db, &recipe.id).await;
    assert_eq!(stored.times_planned, 0);
    assert!(stored.last_planned.is_none());
}

#[tokio::test]
async fn meal_update_rolls_back_counters_when_meal_write_fails() {
    let db = setup_db().await;
    let a = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let b = RecipeService::create(&db, test_recipe_dto("Soup"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &a.id, 1.0)]),
    )
    .await
    .unwrap();
    // `OF servings` keeps the trigger off any write that leaves servings
    // alone, so the failure lands on the meal write itself.
    fail_writes(
        &db,
        "fail_meal_servings",
        "BEFORE UPDATE OF servings ON meals",
    )
    .await;

    MealService::update(
        &db,
        meal.id.clone(),
        servings_update(vec![recipe_serving("alice", &b.id, 1.0)]),
    )
    .await
    .unwrap_err();

    assert_eq!(recipe_row(&db, &a.id).await.times_planned, 1);
    let b_stored = recipe_row(&db, &b.id).await;
    assert_eq!(b_stored.times_planned, 0);
    assert!(b_stored.last_planned.is_none());
    let stored = MealService::get_by_id(&db, meal.id).await.unwrap().unwrap();
    assert_eq!(stored.servings, meal.servings);
}

#[tokio::test]
async fn meal_delete_rolls_back_counters_when_delete_fails() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 1.0)]),
    )
    .await
    .unwrap();
    fail_writes(&db, "fail_meal_delete", "BEFORE DELETE ON meals").await;

    MealService::delete(&db, meal.id.clone()).await.unwrap_err();

    assert_eq!(recipe_row(&db, &recipe.id).await.times_planned, 1);
    assert!(MealService::get_by_id(&db, meal.id)
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn meal_update_moves_counters_between_recipes() {
    let db = setup_db().await;
    let a = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let b = RecipeService::create(&db, test_recipe_dto("Soup"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &a.id, 1.0)]),
    )
    .await
    .unwrap();
    let a_before = recipe_row(&db, &a.id).await;
    assert_eq!(a_before.times_planned, 1);
    assert!(a_before.last_planned.is_some());

    MealService::update(
        &db,
        meal.id,
        servings_update(vec![recipe_serving("alice", &b.id, 1.0)]),
    )
    .await
    .unwrap();

    let a_after = recipe_row(&db, &a.id).await;
    assert_eq!(a_after.times_planned, 0);
    // Removing a recipe from a meal lowers its count but keeps the date it
    // was last planned.
    assert_eq!(a_after.last_planned, a_before.last_planned);
    let b_after = recipe_row(&db, &b.id).await;
    assert_eq!(b_after.times_planned, 1);
    assert!(b_after.last_planned.is_some());
}

#[tokio::test]
async fn meal_delete_decrements_counters_and_floors_at_zero() {
    use sea_orm::ActiveModelTrait;
    let db = setup_db().await;
    let a = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let b = RecipeService::create(&db, test_recipe_dto("Soup"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner(
            "2025-06-10",
            vec![
                recipe_serving("alice", &a.id, 1.0),
                recipe_serving("bob", &b.id, 1.0),
            ],
        ),
    )
    .await
    .unwrap();
    let mut row = recipe_row(&db, &b.id).await.into_active_model();
    row.times_planned = Set(0);
    row.update(&db).await.unwrap();

    MealService::delete(&db, meal.id).await.unwrap();

    assert_eq!(recipe_row(&db, &a.id).await.times_planned, 0);
    assert_eq!(recipe_row(&db, &b.id).await.times_planned, 0);
}

// Collects formatted tracing output so a test can assert that a warning
// was logged.
#[derive(Clone, Default)]
struct CapturedLogs(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl CapturedLogs {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    fn subscriber(&self) -> impl tracing::Subscriber + Send + Sync {
        let logs = self.clone();
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || logs.clone())
            .finish()
    }
}

impl std::io::Write for CapturedLogs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

async fn corrupt_meal_servings(db: &DatabaseConnection, meal_id: &str) {
    use sea_orm::ActiveModelTrait;
    let meal = MealService::get_by_id(db, meal_id.to_string())
        .await
        .unwrap()
        .unwrap();
    let mut row = meal.into_active_model();
    row.servings = Set("not json".to_string());
    row.update(db).await.unwrap();
}

#[tokio::test]
async fn meal_update_with_corrupt_servings_succeeds_and_warns() {
    use tracing::instrument::WithSubscriber;
    let db = setup_db().await;
    let a = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let b = RecipeService::create(&db, test_recipe_dto("Soup"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &a.id, 1.0)]),
    )
    .await
    .unwrap();
    corrupt_meal_servings(&db, &meal.id).await;
    let logs = CapturedLogs::default();

    MealService::update(
        &db,
        meal.id.clone(),
        servings_update(vec![recipe_serving("alice", &b.id, 1.0)]),
    )
    .with_subscriber(logs.subscriber())
    .await
    .unwrap();

    // The stored servings cannot say which recipes the meal already had, so
    // no count moves and the warning names the meal.
    assert_eq!(recipe_row(&db, &a.id).await.times_planned, 1);
    assert_eq!(recipe_row(&db, &b.id).await.times_planned, 0);
    let text = logs.text();
    assert!(
        text.lines()
            .any(|line| line.contains("WARN") && line.contains(&meal.id)),
        "{text}"
    );
}

#[tokio::test]
async fn meal_delete_with_corrupt_servings_succeeds_and_warns() {
    use tracing::instrument::WithSubscriber;
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();
    let meal = MealService::create(
        &db,
        dinner("2025-06-10", vec![recipe_serving("alice", &recipe.id, 1.0)]),
    )
    .await
    .unwrap();
    corrupt_meal_servings(&db, &meal.id).await;
    let logs = CapturedLogs::default();

    MealService::delete(&db, meal.id.clone())
        .with_subscriber(logs.subscriber())
        .await
        .unwrap();

    assert!(MealService::get_by_id(&db, meal.id.clone())
        .await
        .unwrap()
        .is_none());
    let text = logs.text();
    assert!(
        text.lines()
            .any(|line| line.contains("WARN") && line.contains(&meal.id)),
        "{text}"
    );
}

#[tokio::test]
async fn bar_item_bulk_create_is_all_or_nothing() {
    use fewd_lib::dto::{BulkBarItemsDto, CreateBarItemDto};
    use fewd_lib::services::bar_item_service::BarItemService;
    let db = setup_db().await;
    fail_writes(
        &db,
        "fail_boom_item",
        "BEFORE INSERT ON bar_items WHEN NEW.name = 'boom'",
    )
    .await;
    let item = |name: &str| CreateBarItemDto {
        name: name.to_string(),
        category: "spirit".to_string(),
    };

    BarItemService::bulk_create(
        &db,
        BulkBarItemsDto {
            items: vec![item("rum"), item("boom")],
        },
    )
    .await
    .unwrap_err();

    assert!(BarItemService::get_all(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn seed_data_is_all_or_nothing() {
    let db = setup_db().await;
    fail_writes(
        &db,
        "fail_pat",
        "BEFORE INSERT ON people WHEN NEW.name = 'Pat'",
    )
    .await;

    seed_data::seed_if_empty(&db).await.unwrap_err();
    assert!(PersonService::get_all(&db).await.unwrap().is_empty());

    // An all-or-nothing failure leaves the table empty, so the next start
    // seeds every person.
    drop_trigger(&db, "fail_pat").await;
    seed_data::seed_if_empty(&db).await.unwrap();
    assert_eq!(PersonService::get_all(&db).await.unwrap().len(), 4);
}

// `recipe_toggle_favorite` covers the returned rows; this pins the stored
// flag and the error kind for a missing id.
#[tokio::test]
async fn recipe_toggle_favorite_stores_the_flag_and_reports_a_missing_id() {
    let db = setup_db().await;
    let recipe = RecipeService::create(&db, test_recipe_dto("Pasta"))
        .await
        .unwrap();

    RecipeService::toggle_favorite(&db, recipe.id.clone())
        .await
        .unwrap();
    assert!(recipe_row(&db, &recipe.id).await.is_favorite);

    let missing = RecipeService::toggle_favorite(&db, "missing".to_string())
        .await
        .unwrap_err();
    assert!(
        matches!(missing, sea_orm::DbErr::RecordNotFound(_)),
        "{missing:?}"
    );
}

#[tokio::test]
async fn drink_toggle_favorite_flips_the_stored_flag() {
    use fewd_lib::services::drink_recipe_service::DrinkRecipeService;
    let db = setup_db().await;
    let drink = DrinkRecipeService::create(&db, test_drink_dto("Daiquiri"))
        .await
        .unwrap();
    assert!(!drink.is_favorite);

    let on = DrinkRecipeService::toggle_favorite(&db, drink.id.clone())
        .await
        .unwrap();
    assert!(on.is_favorite);
    let off = DrinkRecipeService::toggle_favorite(&db, drink.id.clone())
        .await
        .unwrap();
    assert!(!off.is_favorite);

    let missing = DrinkRecipeService::toggle_favorite(&db, "missing".to_string())
        .await
        .unwrap_err();
    assert!(
        matches!(missing, sea_orm::DbErr::RecordNotFound(_)),
        "{missing:?}"
    );
}

// ─── Person nutrition targets ───────────────────────────────────

#[tokio::test]
async fn person_targets_round_trip() {
    let db = setup_db().await;
    let created = PersonService::create(
        &db,
        CreatePersonDto {
            calorie_target: Some(2200),
            protein_target_grams: Some(150),
            ..test_person_dto("Alice")
        },
    )
    .await
    .unwrap();
    assert_eq!(created.calorie_target, Some(2200));
    assert_eq!(created.protein_target_grams, Some(150));
    assert_eq!(created.carbs_target_grams, None);
    assert_eq!(created.fat_target_grams, None);

    let updated = PersonService::update(
        &db,
        created.id.clone(),
        fewd_lib::dto::UpdatePersonDto {
            carbs_target_grams: Some(Some(250)),
            fat_target_grams: Some(Some(70)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.calorie_target, Some(2200));
    assert_eq!(updated.protein_target_grams, Some(150));
    assert_eq!(updated.carbs_target_grams, Some(250));
    assert_eq!(updated.fat_target_grams, Some(70));

    let stored = PersonService::get_by_id(&db, created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored, updated);
}

#[tokio::test]
async fn person_target_clears_with_explicit_null() {
    let db = setup_db().await;
    let created = PersonService::create(
        &db,
        CreatePersonDto {
            calorie_target: Some(2000),
            protein_target_grams: Some(100),
            ..test_person_dto("Alice")
        },
    )
    .await
    .unwrap();

    // An explicit null clears the calorie target; the absent protein field stays.
    let dto: fewd_lib::dto::UpdatePersonDto =
        serde_json::from_value(serde_json::json!({ "calorie_target": null })).unwrap();
    let updated = PersonService::update(&db, created.id.clone(), dto)
        .await
        .unwrap();
    assert_eq!(updated.calorie_target, None);
    assert_eq!(updated.protein_target_grams, Some(100));

    let stored = PersonService::get_by_id(&db, created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.calorie_target, None);
    assert_eq!(stored.protein_target_grams, Some(100));
}

#[tokio::test]
async fn person_target_out_of_range_is_rejected() {
    use fewd_lib::services::service_error::ServiceError;

    let db = setup_db().await;
    let person = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();

    let message = |err: ServiceError| match err {
        ServiceError::Validation(e) => e.to_string(),
        other => panic!("expected a validation error, got {other:?}"),
    };

    for (calories, protein, carbs, fat, field) in [
        (Some(0), None, None, None, "calorie_target"),
        (Some(10001), None, None, None, "calorie_target"),
        (None, Some(1001), None, None, "protein_target_grams"),
        (None, Some(0), None, None, "protein_target_grams"),
        (None, None, Some(0), None, "carbs_target_grams"),
        (None, None, Some(1001), None, "carbs_target_grams"),
        (None, None, None, Some(0), "fat_target_grams"),
        (None, None, None, Some(1001), "fat_target_grams"),
    ] {
        let update = fewd_lib::dto::UpdatePersonDto {
            calorie_target: calories.map(Some),
            protein_target_grams: protein.map(Some),
            carbs_target_grams: carbs.map(Some),
            fat_target_grams: fat.map(Some),
            ..Default::default()
        };
        let err = PersonService::update(&db, person.id.clone(), update)
            .await
            .unwrap_err();
        let text = message(err);
        assert!(text.starts_with(field), "{field}");
        // The message holds for every caller, so it says nothing about
        // how a target is cleared.
        assert!(!text.contains("clear"), "{text}");

        let create = CreatePersonDto {
            calorie_target: calories,
            protein_target_grams: protein,
            carbs_target_grams: carbs,
            fat_target_grams: fat,
            ..test_person_dto("Bob")
        };
        let err = PersonService::create(&db, create).await.unwrap_err();
        assert!(message(err).starts_with(field), "{field}");
    }

    // Nothing was written by the rejected calls.
    let stored = PersonService::get_by_id(&db, person.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.calorie_target, None);
    assert_eq!(PersonService::get_all(&db).await.unwrap().len(), 1);

    // The bounds themselves are accepted.
    let ok = PersonService::create(
        &db,
        CreatePersonDto {
            calorie_target: Some(10000),
            fat_target_grams: Some(1),
            carbs_target_grams: Some(1000),
            ..test_person_dto("Cy")
        },
    )
    .await
    .unwrap();
    assert_eq!(ok.calorie_target, Some(10000));
}

// --- NutritionSummaryService Tests ---

fn nutrition(
    calories: Option<i32>,
    protein: Option<i32>,
    carbs: Option<i32>,
    fat: Option<i32>,
) -> fewd_lib::dto::NutritionDto {
    fewd_lib::dto::NutritionDto {
        calories,
        protein_grams: protein,
        carbs_grams: carbs,
        fat_grams: fat,
        notes: None,
    }
}

async fn summary_recipe(
    db: &DatabaseConnection,
    name: &str,
    nutrition_per_serving: Option<fewd_lib::dto::NutritionDto>,
) -> fewd_lib::entities::recipe::Model {
    RecipeService::create(
        db,
        CreateRecipeDto {
            nutrition_per_serving,
            ..test_recipe_dto(name)
        },
    )
    .await
    .unwrap()
}

async fn summary_meal(
    db: &DatabaseConnection,
    date: &str,
    meal_type: MealType,
    servings: Vec<PersonServingDto>,
) -> fewd_lib::entities::meal::Model {
    MealService::create(
        db,
        CreateMealDto {
            date: date.to_string(),
            meal_type,
            order_index: 0,
            servings,
        },
    )
    .await
    .unwrap()
}

fn day(s: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[tokio::test]
async fn summary_scales_by_servings_count() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = summary_recipe(
        &db,
        "Lasagna",
        Some(nutrition(Some(400), Some(30), None, None)),
    )
    .await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &recipe.id, 0.5)],
    )
    .await;

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
        .await
        .unwrap()
        .days;

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].person_id, alice.id);
    assert_eq!(rows[0].date, day("2026-03-02"));
    assert_eq!(rows[0].totals.calories, 200.0);
    assert_eq!(rows[0].totals.protein_grams, 15.0);
}

#[tokio::test]
async fn summary_sums_across_meals_in_a_day_per_person() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let bob = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();
    let oats = summary_recipe(
        &db,
        "Oats",
        Some(nutrition(Some(300), Some(10), Some(50), Some(5))),
    )
    .await;
    let stew = summary_recipe(
        &db,
        "Stew",
        Some(nutrition(Some(500), Some(40), Some(30), Some(20))),
    )
    .await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Breakfast,
        vec![
            recipe_serving(&alice.id, &oats.id, 1.0),
            recipe_serving(&bob.id, &oats.id, 2.0),
        ],
    )
    .await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &stew.id, 1.0)],
    )
    .await;
    summary_meal(
        &db,
        "2026-03-03",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &stew.id, 1.0)],
    )
    .await;

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-03"), None)
        .await
        .unwrap()
        .days;

    let key: Vec<(String, chrono::NaiveDate)> =
        rows.iter().map(|r| (r.person_id.clone(), r.date)).collect();
    let mut expected = vec![
        (alice.id.clone(), day("2026-03-02")),
        (bob.id.clone(), day("2026-03-02")),
        (alice.id.clone(), day("2026-03-03")),
    ];
    expected.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    assert_eq!(key, expected);
    let alice_monday = rows
        .iter()
        .find(|r| r.person_id == alice.id && r.date == day("2026-03-02"))
        .unwrap();
    assert_eq!(alice_monday.totals.calories, 800.0);
    assert_eq!(alice_monday.totals.protein_grams, 50.0);
    assert_eq!(alice_monday.totals.carbs_grams, 80.0);
    assert_eq!(alice_monday.totals.fat_grams, 25.0);
    let bob_monday = rows.iter().find(|r| r.person_id == bob.id).unwrap();
    assert_eq!(bob_monday.totals.calories, 600.0);
}

#[tokio::test]
async fn summary_lists_recipe_without_nutrition_as_uncounted() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let bare = summary_recipe(&db, "Mystery", None).await;
    let meal = summary_meal(
        &db,
        "2026-03-02",
        MealType::Lunch,
        vec![recipe_serving(&alice.id, &bare.id, 1.0)],
    )
    .await;

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
        .await
        .unwrap()
        .days;

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].totals.calories, 0.0);
    assert_eq!(
        rows[0].uncounted,
        vec![UncountedServing {
            meal_id: meal.id,
            meal_type: MealType::Lunch,
            recipe_id: Some(bare.id),
            reason: UncountedReason::RecipeHasNoNutrition,
        }]
    );
}

#[tokio::test]
async fn summary_counts_known_macros_and_flags_partial_nutrition() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let partial = summary_recipe(
        &db,
        "Partial",
        Some(nutrition(Some(250), None, Some(10), Some(4))),
    )
    .await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Lunch,
        vec![recipe_serving(&alice.id, &partial.id, 2.0)],
    )
    .await;

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
        .await
        .unwrap()
        .days;

    assert_eq!(rows[0].totals.calories, 500.0);
    assert_eq!(rows[0].totals.protein_grams, 0.0);
    assert_eq!(rows[0].totals.carbs_grams, 20.0);
    assert_eq!(rows[0].totals.fat_grams, 8.0);
    assert_eq!(rows[0].uncounted.len(), 1);
    assert_eq!(
        rows[0].uncounted[0].reason,
        UncountedReason::PartialNutrition {
            missing: vec!["protein_grams"]
        }
    );
}

#[tokio::test]
async fn summary_lists_adhoc_and_deleted_recipe_servings_as_uncounted() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let gone = summary_recipe(&db, "Gone", Some(nutrition(Some(100), None, None, None))).await;
    let meal = summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![
            recipe_serving(&alice.id, &gone.id, 1.0),
            PersonServingDto::Adhoc {
                person_id: alice.id.clone(),
                adhoc_items: vec![],
                notes: None,
            },
        ],
    )
    .await;
    RecipeService::delete(&db, gone.id.clone()).await.unwrap();

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
        .await
        .unwrap()
        .days;

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].totals, NutritionTotals::default());
    assert_eq!(
        rows[0].uncounted,
        vec![
            UncountedServing {
                meal_id: meal.id.clone(),
                meal_type: MealType::Dinner,
                recipe_id: Some(gone.id),
                reason: UncountedReason::RecipeMissing,
            },
            UncountedServing {
                meal_id: meal.id,
                meal_type: MealType::Dinner,
                recipe_id: None,
                reason: UncountedReason::AdhocItems,
            },
        ]
    );
}

#[tokio::test]
async fn summary_filters_to_requested_people() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let bob = PersonService::create(&db, test_person_dto("Bob"))
        .await
        .unwrap();
    let recipe = summary_recipe(&db, "Soup", Some(nutrition(Some(100), None, None, None))).await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![
            recipe_serving(&alice.id, &recipe.id, 1.0),
            recipe_serving(&bob.id, &recipe.id, 1.0),
        ],
    )
    .await;

    let only_bob = [bob.id.clone()];
    let rows = NutritionSummaryService::summarize(
        &db,
        day("2026-03-02"),
        day("2026-03-02"),
        Some(&only_bob),
    )
    .await
    .unwrap()
    .days;

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].person_id, bob.id);
}

#[tokio::test]
async fn summary_survives_unreadable_servings_and_unreadable_nutrition() {
    use sea_orm::ActiveModelTrait;

    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = summary_recipe(&db, "Soup", Some(nutrition(Some(100), None, None, None))).await;
    let broken_meal = summary_meal(
        &db,
        "2026-03-02",
        MealType::Lunch,
        vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
    )
    .await;
    let mut active = broken_meal.into_active_model();
    active.servings = Set("not json".to_string());
    active.update(&db).await.unwrap();
    let good_meal = summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
    )
    .await;
    let mut active = recipe.clone().into_active_model();
    active.nutrition_per_serving = Set(Some("{not json".to_string()));
    active.update(&db).await.unwrap();

    let rows = NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
        .await
        .unwrap()
        .days;

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].totals, NutritionTotals::default());
    assert_eq!(
        rows[0].uncounted,
        vec![UncountedServing {
            meal_id: good_meal.id,
            meal_type: MealType::Dinner,
            recipe_id: Some(recipe.id),
            reason: UncountedReason::RecipeHasNoNutrition,
        }]
    );
}

#[tokio::test]
async fn summary_reports_a_meal_with_unreadable_servings() {
    use sea_orm::ActiveModelTrait;

    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = summary_recipe(&db, "Soup", Some(nutrition(Some(100), None, None, None))).await;
    let lunch = summary_meal(
        &db,
        "2026-03-02",
        MealType::Lunch,
        vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
    )
    .await;
    let mut active = lunch.clone().into_active_model();
    active.servings = Set("not json".to_string());
    active.update(&db).await.unwrap();
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
    )
    .await;

    let summary =
        NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
            .await
            .unwrap();

    assert_eq!(summary.days.len(), 1);
    assert_eq!(summary.days[0].totals.calories, 100.0);
    assert_eq!(
        summary.unreadable_meals,
        vec![UnreadableMeal {
            meal_id: lunch.id,
            date: day("2026-03-02"),
            meal_type: MealType::Lunch,
        }]
    );
}

#[tokio::test]
async fn summary_has_no_unreadable_meals_when_all_parse() {
    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = summary_recipe(&db, "Soup", Some(nutrition(Some(100), None, None, None))).await;
    summary_meal(
        &db,
        "2026-03-02",
        MealType::Dinner,
        vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
    )
    .await;

    let summary =
        NutritionSummaryService::summarize(&db, day("2026-03-02"), day("2026-03-02"), None)
            .await
            .unwrap();

    assert_eq!(summary.days.len(), 1);
    assert!(summary.unreadable_meals.is_empty());
}

#[tokio::test]
async fn summary_lists_non_positive_servings_count_as_uncounted() {
    use sea_orm::ActiveModelTrait;

    let db = setup_db().await;
    let alice = PersonService::create(&db, test_person_dto("Alice"))
        .await
        .unwrap();
    let recipe = summary_recipe(&db, "Soup", Some(nutrition(Some(400), None, None, None))).await;

    for (index, count) in [0.0, -1.0].into_iter().enumerate() {
        let date = format!("2026-03-0{}", index + 2);
        let meal = summary_meal(
            &db,
            &date,
            MealType::Dinner,
            vec![recipe_serving(&alice.id, &recipe.id, 1.0)],
        )
        .await;
        // The service rejects these counts on write, so the row is
        // rewritten directly, as a row stored before that check would be.
        let servings =
            serde_json::to_string(&vec![recipe_serving(&alice.id, &recipe.id, count)]).unwrap();
        let mut active = meal.clone().into_active_model();
        active.servings = Set(servings);
        active.update(&db).await.unwrap();

        let summary = NutritionSummaryService::summarize(&db, day(&date), day(&date), None)
            .await
            .unwrap();

        assert_eq!(summary.days.len(), 1, "count {count}");
        assert_eq!(
            summary.days[0].totals,
            NutritionTotals::default(),
            "count {count}"
        );
        assert_eq!(
            summary.days[0].uncounted,
            vec![UncountedServing {
                meal_id: meal.id,
                meal_type: MealType::Dinner,
                recipe_id: Some(recipe.id.clone()),
                reason: UncountedReason::InvalidServingsCount,
            }],
            "count {count}"
        );
    }
}

// --- Recipe make-ahead facts ---

fn make_ahead_dto(name: &str, keeps_days: Option<i32>) -> CreateRecipeDto {
    CreateRecipeDto {
        keeps_days,
        freezer_friendly: Some(true),
        make_ahead_notes: Some("Reheat covered at 350F.".to_string()),
        ..test_recipe_dto(name)
    }
}

fn update_make_ahead(
    keeps_days: Option<Option<i32>>,
    freezer_friendly: Option<Option<bool>>,
    make_ahead_notes: Option<Option<String>>,
) -> UpdateRecipeDto {
    UpdateRecipeDto {
        name: None,
        description: None,
        prep_time: None,
        cook_time: None,
        total_time: None,
        servings: None,
        portion_size: None,
        instructions: None,
        ingredients: None,
        nutrition_per_serving: None,
        tags: None,
        notes: None,
        icon: None,
        keeps_days,
        freezer_friendly,
        make_ahead_notes,
        is_favorite: None,
        rating: None,
    }
}

#[tokio::test]
async fn recipe_make_ahead_round_trips() {
    let db = setup_db().await;
    let created = RecipeService::create(&db, make_ahead_dto("Lasagna", Some(4)))
        .await
        .unwrap();
    assert_eq!(created.keeps_days, Some(4));
    assert_eq!(created.freezer_friendly, Some(true));
    assert_eq!(
        created.make_ahead_notes.as_deref(),
        Some("Reheat covered at 350F.")
    );

    let stored = RecipeService::get_by_id(&db, created.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.keeps_days, Some(4));
    assert_eq!(stored.freezer_friendly, Some(true));
    assert_eq!(
        stored.make_ahead_notes.as_deref(),
        Some("Reheat covered at 350F.")
    );

    let updated = RecipeService::update(
        &db,
        created.id.clone(),
        update_make_ahead(
            Some(Some(0)),
            Some(Some(false)),
            Some(Some("  Serve fresh.  ".to_string())),
        ),
    )
    .await
    .unwrap();
    assert_eq!(updated.keeps_days, Some(0));
    assert_eq!(updated.freezer_friendly, Some(false));
    assert_eq!(updated.make_ahead_notes.as_deref(), Some("Serve fresh."));

    // An update that leaves the fields out keeps the stored values.
    let untouched = RecipeService::update(
        &db,
        created.id,
        UpdateRecipeDto {
            notes: Some(Some("Family favorite".to_string())),
            ..update_make_ahead(None, None, None)
        },
    )
    .await
    .unwrap();
    assert_eq!(untouched.keeps_days, Some(0));
    assert_eq!(untouched.freezer_friendly, Some(false));
    assert_eq!(untouched.make_ahead_notes.as_deref(), Some("Serve fresh."));
}

#[tokio::test]
async fn recipe_make_ahead_blank_notes_are_stored_as_null() {
    let db = setup_db().await;
    let created = RecipeService::create(
        &db,
        CreateRecipeDto {
            make_ahead_notes: Some("   ".to_string()),
            ..test_recipe_dto("Soup")
        },
    )
    .await
    .unwrap();
    assert_eq!(created.make_ahead_notes, None);

    let with_notes = RecipeService::create(&db, make_ahead_dto("Stew", Some(3)))
        .await
        .unwrap();
    assert!(with_notes.make_ahead_notes.is_some());
    let updated = RecipeService::update(
        &db,
        with_notes.id,
        update_make_ahead(None, None, Some(Some("\n\t".to_string()))),
    )
    .await
    .unwrap();
    assert_eq!(updated.make_ahead_notes, None);
}

#[tokio::test]
async fn recipe_make_ahead_clears_with_explicit_null() {
    let db = setup_db().await;
    let created = RecipeService::create(&db, make_ahead_dto("Chili", Some(5)))
        .await
        .unwrap();
    assert_eq!(created.keeps_days, Some(5));
    assert_eq!(created.freezer_friendly, Some(true));
    assert!(created.make_ahead_notes.is_some());

    let cleared = RecipeService::update(
        &db,
        created.id.clone(),
        update_make_ahead(Some(None), Some(None), Some(None)),
    )
    .await
    .unwrap();
    assert_eq!(cleared.keeps_days, None);
    assert_eq!(cleared.freezer_friendly, None);
    assert_eq!(cleared.make_ahead_notes, None);

    let stored = RecipeService::get_by_id(&db, created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.keeps_days, None);
    assert_eq!(stored.freezer_friendly, None);
    assert_eq!(stored.make_ahead_notes, None);

    // Over the wire, JSON null clears and an absent key leaves the value.
    let null_body: UpdateRecipeDto = serde_json::from_str(r#"{"keeps_days": null}"#).unwrap();
    assert_eq!(null_body.keeps_days, Some(None));
    let absent_body: UpdateRecipeDto = serde_json::from_str("{}").unwrap();
    assert_eq!(absent_body.keeps_days, None);
}

#[tokio::test]
async fn keeps_days_out_of_range_is_rejected() {
    let db = setup_db().await;
    for bad in [-1, 366] {
        let err = RecipeService::create(&db, make_ahead_dto("Too Long", Some(bad)))
            .await
            .unwrap_err();
        let message = validation_message(&err);
        assert!(message.starts_with("keeps_days"), "{message}");
        assert!(message.contains("0 to 365"), "{message}");
        assert!(message.contains(&format!("got {bad}")), "{message}");
    }
    assert!(RecipeService::get_all(&db).await.unwrap().is_empty());

    let ok = RecipeService::create(&db, make_ahead_dto("Edge", Some(365)))
        .await
        .unwrap();
    for bad in [-1, 366] {
        let err = RecipeService::update(
            &db,
            ok.id.clone(),
            update_make_ahead(Some(Some(bad)), None, None),
        )
        .await
        .unwrap_err();
        let message = validation_message(&err);
        assert!(message.starts_with("keeps_days"), "{message}");
        assert!(message.contains(&format!("got {bad}")), "{message}");
    }
    let stored = RecipeService::get_by_id(&db, ok.id).await.unwrap().unwrap();
    assert_eq!(stored.keeps_days, Some(365));
}

#[tokio::test]
async fn search_min_keeps_days_excludes_null_and_shorter() {
    let db = setup_db().await;
    for (name, keeps) in [
        ("Never Set", None),
        ("Fresh Only", Some(0)),
        ("Three Days", Some(3)),
        ("Five Days", Some(5)),
    ] {
        RecipeService::create(&db, make_ahead_dto(name, keeps))
            .await
            .unwrap();
    }

    let search = |min: i32| {
        let db = &db;
        async move {
            let found = RecipeService::search_filtered(
                db,
                SearchFilters {
                    min_keeps_days: Some(min),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            found.into_iter().map(|r| r.name).collect::<Vec<_>>()
        }
    };
    assert_eq!(search(3).await, vec!["Five Days", "Three Days"]);
    assert_eq!(search(4).await, vec!["Five Days"]);
    // Zero is a real filter value, and still skips the recipe with no value.
    assert_eq!(
        search(0).await,
        vec!["Five Days", "Fresh Only", "Three Days"]
    );
}

#[tokio::test]
async fn scaled_and_adapted_children_copy_make_ahead() {
    use fewd_lib::services::recipe_variant::{build_variant_dto, VariantSpec};

    let db = setup_db().await;
    let parent = RecipeService::create(&db, make_ahead_dto("Lasagna", Some(4)))
        .await
        .unwrap();

    let dto = build_variant_dto(
        &parent,
        VariantSpec {
            name: "Lasagna, no dairy".to_string(),
            description: None,
            ingredient_changes: vec![],
            instruction_change: None,
            tags: None,
            notes: None,
        },
    )
    .unwrap();
    let child = RecipeService::create(&db, dto).await.unwrap();
    let stored = RecipeService::get_by_id(&db, child.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.keeps_days, Some(4));
    assert_eq!(stored.freezer_friendly, Some(true));
    assert_eq!(
        stored.make_ahead_notes.as_deref(),
        Some("Reheat covered at 350F.")
    );
}

#[tokio::test]
async fn prep_tables_round_trip_a_session_and_a_task() {
    use fewd_lib::entities::{prep_session, prep_task};
    use sea_orm::ActiveModelTrait;

    let db = setup_db().await;
    let now = chrono::Utc::now();
    let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
    prep_session::ActiveModel {
        id: Set("session-1".to_string()),
        date: Set(date),
        title: Set("Sunday prep".to_string()),
        notes: Set(None),
        skipped_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&db)
    .await
    .unwrap();
    let meal_ids = serde_json::to_string(&["meal-a", "meal-b"]).unwrap();
    prep_task::ActiveModel {
        id: Set("task-1".to_string()),
        session_id: Set("session-1".to_string()),
        order_index: Set(0),
        text: Set("Chop onions".to_string()),
        duration_minutes: Set(Some(15)),
        recipe_id: Set(None),
        meal_ids: Set(meal_ids),
        person_ids: Set("[]".to_string()),
        completed_at: Set(None),
    }
    .insert(&db)
    .await
    .unwrap();

    let session = prep_session::Entity::find_by_id("session-1")
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.title, "Sunday prep");
    assert_eq!(session.date, date);
    assert_eq!(session.notes, None);
    assert_eq!(session.skipped_at, None);

    let task = prep_task::Entity::find_by_id("task-1")
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    let ids: Vec<String> = serde_json::from_str(&task.meal_ids).unwrap();
    assert_eq!(ids, ["meal-a", "meal-b"]);
    assert_eq!(task.person_ids, "[]");
    assert_eq!(task.duration_minutes, Some(15));
    assert_eq!(task.completed_at, None);
}

// --- Prep session service ---

mod prep_session_service_tests {
    use super::{setup_db, test_person_dto, test_recipe_dto};
    use fewd_lib::dto::{
        CreateMealDto, CreatePrepSessionDto, MealType, PersonServingDto, PrepSessionDto,
        PrepTaskInputDto, UpdateMealDto, UpdatePrepSessionDto,
    };
    use fewd_lib::entities::{person, prep_task};
    use fewd_lib::services::meal_service::MealService;
    use fewd_lib::services::person_service::PersonService;
    use fewd_lib::services::prep_session_service::PrepSessionService;
    use fewd_lib::services::prep_state::meal_prep;
    use fewd_lib::services::recipe_service::RecipeService;
    use fewd_lib::services::service_error::{ServiceError, ValidationError};
    use sea_orm::{
        ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter, Set,
    };

    fn task(text: &str) -> PrepTaskInputDto {
        PrepTaskInputDto {
            text: text.to_string(),
            duration_minutes: None,
            recipe_id: None,
            meal_ids: vec![],
            person_ids: vec![],
            completed: None,
        }
    }

    fn session_dto(tasks: Vec<PrepTaskInputDto>) -> CreatePrepSessionDto {
        CreatePrepSessionDto {
            date: "2026-12-27".to_string(),
            title: "Sunday prep".to_string(),
            notes: None,
            tasks,
        }
    }

    fn tasks_update(tasks: Vec<PrepTaskInputDto>) -> UpdatePrepSessionDto {
        UpdatePrepSessionDto {
            tasks: Some(tasks),
            ..Default::default()
        }
    }

    async fn make_meal(db: &DatabaseConnection, date: &str) -> String {
        let person = PersonService::create(db, test_person_dto("Cook"))
            .await
            .unwrap();
        MealService::create(
            db,
            CreateMealDto {
                date: date.to_string(),
                meal_type: MealType::Dinner,
                order_index: 0,
                servings: vec![PersonServingDto::Adhoc {
                    person_id: person.id,
                    adhoc_items: vec![],
                    notes: None,
                }],
            },
        )
        .await
        .unwrap()
        .id
    }

    fn texts(session: &PrepSessionDto) -> Vec<&str> {
        session.tasks.iter().map(|t| t.text.as_str()).collect()
    }

    fn done(session: &PrepSessionDto) -> Vec<bool> {
        session
            .tasks
            .iter()
            .map(|t| t.completed_at.is_some())
            .collect()
    }

    #[tokio::test]
    async fn prep_session_round_trips_with_ordered_tasks() {
        let db = setup_db().await;
        let meal_id = make_meal(&db, "2026-12-28").await;
        let recipe = RecipeService::create(&db, test_recipe_dto("Egg cups"))
            .await
            .unwrap();
        let person = PersonService::create(&db, test_person_dto("Helper"))
            .await
            .unwrap();

        let mut first = task("  Bake egg cups ");
        first.duration_minutes = Some(25);
        first.recipe_id = Some(recipe.id.clone());
        first.meal_ids = vec![meal_id.clone()];
        first.person_ids = vec![person.id.clone()];
        let mut dto = session_dto(vec![first, task("Chop onions")]);
        dto.title = "  Sunday prep ".to_string();
        dto.notes = Some("Radio on".to_string());

        let created = PrepSessionService::create(&db, dto).await.unwrap();
        assert_eq!(created.title, "Sunday prep");
        assert_eq!(created.date, "2026-12-27");
        assert_eq!(created.notes.as_deref(), Some("Radio on"));
        assert_eq!(created.skipped_at, None);
        assert_eq!(texts(&created), ["Bake egg cups", "Chop onions"]);
        assert_eq!(
            created
                .tasks
                .iter()
                .map(|t| t.order_index)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(created.tasks[0].duration_minutes, Some(25));
        assert_eq!(created.tasks[0].recipe_id.as_deref(), Some(&*recipe.id));
        assert_eq!(created.tasks[0].meal_ids, [meal_id]);
        assert_eq!(created.tasks[0].person_ids, [person.id]);
        assert_eq!(done(&created), [false, false]);

        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.id, created.id);
        assert_eq!(texts(&stored), ["Bake egg cups", "Chop onions"]);
        assert_eq!(stored.tasks[0].meal_ids, created.tasks[0].meal_ids);
        assert!(PrepSessionService::get_by_id(&db, "missing")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn reordering_tasks_keeps_their_completion() {
        let db = setup_db().await;
        let created = PrepSessionService::create(
            &db,
            session_dto(vec![task("Bake egg cups"), task("Chop onions")]),
        )
        .await
        .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();

        let updated = PrepSessionService::update(
            &db,
            created.id.clone(),
            tasks_update(vec![task("Chop onions"), task("Bake egg cups")]),
        )
        .await
        .unwrap();

        assert_eq!(texts(&updated), ["Chop onions", "Bake egg cups"]);
        assert_eq!(done(&updated), [false, true]);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done(&stored), [false, true]);
    }

    #[tokio::test]
    async fn explicit_completed_overrides_carried_completion() {
        let db = setup_db().await;
        let created = PrepSessionService::create(
            &db,
            session_dto(vec![task("Bake egg cups"), task("Chop onions")]),
        )
        .await
        .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();
        let old_time = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap()
            .tasks[0]
            .completed_at;

        let mut cleared = task("Bake egg cups");
        cleared.completed = Some(false);
        let mut finished = task("Chop onions");
        finished.completed = Some(true);
        let updated = PrepSessionService::update(
            &db,
            created.id.clone(),
            tasks_update(vec![cleared, finished]),
        )
        .await
        .unwrap();
        assert_eq!(done(&updated), [false, true]);

        // Completing an already-complete task keeps its old time.
        let mut again = task("Bake egg cups");
        again.completed = Some(true);
        let mut kept = task("Chop onions");
        kept.completed = Some(true);
        let first = PrepSessionService::update(
            &db,
            created.id.clone(),
            tasks_update(vec![kept.clone(), again]),
        )
        .await
        .unwrap();
        let chop_time = updated.tasks[1].completed_at;
        assert_eq!(first.tasks[0].completed_at, chop_time);
        assert!(first.tasks[1].completed_at.is_some());
        assert_ne!(first.tasks[1].completed_at, old_time);
        let again_kept = PrepSessionService::update(
            &db,
            created.id,
            tasks_update(vec![kept, {
                let mut t = task("Bake egg cups");
                t.completed = Some(true);
                t
            }]),
        )
        .await
        .unwrap();
        assert_eq!(
            again_kept.tasks[1].completed_at,
            first.tasks[1].completed_at
        );
    }

    #[tokio::test]
    async fn unknown_meal_id_in_a_task_is_rejected() {
        let db = setup_db().await;
        let mut bad = task("Bake egg cups");
        bad.meal_ids = vec!["no-such-meal".to_string()];
        let err = PrepSessionService::create(&db, session_dto(vec![bad]))
            .await
            .unwrap_err();
        match err {
            ServiceError::Validation(ValidationError::UnknownPrepTaskReference {
                field,
                kind,
                id,
            }) => {
                assert_eq!(field, "tasks[1].meal_ids[1]");
                assert_eq!(kind, "meal");
                assert_eq!(id, "no-such-meal");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        let listed = PrepSessionService::list_for_date_range(
            &db,
            chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
        )
        .await
        .unwrap();
        assert!(listed.is_empty(), "a rejected create stores nothing");
    }

    #[tokio::test]
    async fn unknown_recipe_and_person_ids_are_rejected_and_inactive_people_are_known() {
        let db = setup_db().await;
        let mut bad_recipe = task("Bake");
        bad_recipe.recipe_id = Some("no-recipe".to_string());
        let err = PrepSessionService::create(&db, session_dto(vec![bad_recipe]))
            .await
            .unwrap_err();
        assert!(
            matches!(
                &err,
                ServiceError::Validation(ValidationError::UnknownPrepTaskReference {
                    kind: "recipe",
                    ..
                })
            ),
            "{err:?}"
        );
        let mut bad_person = task("Bake");
        bad_person.person_ids = vec!["no-person".to_string()];
        let err = PrepSessionService::create(&db, session_dto(vec![bad_person]))
            .await
            .unwrap_err();
        assert!(
            matches!(
                &err,
                ServiceError::Validation(ValidationError::UnknownPrepTaskReference {
                    kind: "person",
                    ..
                })
            ),
            "{err:?}"
        );

        let inactive = PersonService::create(&db, test_person_dto("Away"))
            .await
            .unwrap();
        let mut model = person::Entity::find_by_id(inactive.id.clone())
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .into_active_model();
        model.is_active = Set(false);
        sea_orm::ActiveModelTrait::update(model, &db).await.unwrap();
        let mut ok = task("Bake");
        ok.person_ids = vec![inactive.id];
        PrepSessionService::create(&db, session_dto(vec![ok]))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn blank_and_out_of_range_input_is_rejected_with_the_field_and_value() {
        let db = setup_db().await;
        let mut dto = session_dto(vec![]);
        dto.title = "   ".to_string();
        let err = PrepSessionService::create(&db, dto).await.unwrap_err();
        assert!(
            matches!(
                &err,
                ServiceError::Validation(ValidationError::EmptyField { field: "title" })
            ),
            "{err:?}"
        );

        let err = PrepSessionService::create(&db, session_dto(vec![task("ok"), task("  ")]))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ServiceError::Validation(ValidationError::EmptyPrepTaskText { field }) if field == "tasks[2].text"),
            "{err:?}"
        );

        let mut short = task("ok");
        short.duration_minutes = Some(0);
        let err = PrepSessionService::create(&db, session_dto(vec![short]))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ServiceError::Validation(ValidationError::PrepTaskDurationTooShort { field, value: 0 }) if field == "tasks[1].duration_minutes"),
            "{err:?}"
        );

        let mut bad_date = session_dto(vec![]);
        bad_date.date = "nope".to_string();
        let err = PrepSessionService::create(&db, bad_date).await.unwrap_err();
        assert!(
            matches!(&err, ServiceError::Validation(ValidationError::InvalidDate(d)) if d == "nope"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn skip_and_unskip_set_and_clear_skipped_at() {
        let db = setup_db().await;
        let created = PrepSessionService::create(&db, session_dto(vec![task("Bake")]))
            .await
            .unwrap();
        let skipped = PrepSessionService::update(
            &db,
            created.id.clone(),
            UpdatePrepSessionDto {
                skipped: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(skipped.skipped_at.is_some());
        assert_eq!(texts(&skipped), ["Bake"]);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert!(stored.skipped_at.is_some());

        let unskipped = PrepSessionService::update(
            &db,
            created.id.clone(),
            UpdatePrepSessionDto {
                skipped: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(unskipped.skipped_at, None);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.skipped_at, None);
    }

    #[tokio::test]
    async fn deleting_a_session_deletes_its_tasks() {
        let db = setup_db().await;
        let doomed = PrepSessionService::create(&db, session_dto(vec![task("A"), task("B")]))
            .await
            .unwrap();
        let kept = PrepSessionService::create(&db, session_dto(vec![task("C")]))
            .await
            .unwrap();

        PrepSessionService::delete(&db, doomed.id.clone())
            .await
            .unwrap();

        assert!(PrepSessionService::get_by_id(&db, &doomed.id)
            .await
            .unwrap()
            .is_none());
        let orphans = prep_task::Entity::find()
            .filter(prep_task::Column::SessionId.eq(doomed.id.clone()))
            .all(&db)
            .await
            .unwrap();
        assert!(orphans.is_empty());
        let remaining = prep_task::Entity::find().all(&db).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].session_id, kept.id);
    }

    #[tokio::test]
    async fn deleting_a_meal_removes_it_from_tasks_and_keeps_the_task() {
        let db = setup_db().await;
        let gone = make_meal(&db, "2026-12-28").await;
        let stays = make_meal(&db, "2026-12-29").await;
        let mut both = task("Shared prep");
        both.meal_ids = vec![gone.clone(), stays.clone()];
        let mut only = task("Solo prep");
        only.meal_ids = vec![gone.clone()];
        let created = PrepSessionService::create(&db, session_dto(vec![both, only]))
            .await
            .unwrap();

        MealService::delete(&db, gone).await.unwrap();

        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(texts(&stored), ["Shared prep", "Solo prep"]);
        assert_eq!(stored.tasks[0].meal_ids, [stays]);
        assert!(stored.tasks[1].meal_ids.is_empty());
    }

    fn recipe_serving(person_id: &str, recipe_id: &str, count: f64) -> PersonServingDto {
        PersonServingDto::Recipe {
            person_id: person_id.to_string(),
            recipe_id: recipe_id.to_string(),
            servings_count: count,
            notes: None,
            day_of_note: None,
        }
    }

    // A recipe meal plus a session whose tasks are all attached to the meal.
    struct RecipeMealFixture {
        meal_id: String,
        person_id: String,
        recipe_a: String,
        recipe_b: String,
        session_id: String,
    }

    async fn recipe_meal_with_tasks(
        db: &DatabaseConnection,
        specs: &[(&str, Option<&str>, bool)],
    ) -> RecipeMealFixture {
        let person = PersonService::create(db, test_person_dto("Eater"))
            .await
            .unwrap();
        let a = RecipeService::create(db, test_recipe_dto("Recipe A"))
            .await
            .unwrap();
        let b = RecipeService::create(db, test_recipe_dto("Recipe B"))
            .await
            .unwrap();
        let meal = MealService::create(
            db,
            CreateMealDto {
                date: "2026-12-28".to_string(),
                meal_type: MealType::Dinner,
                order_index: 2,
                servings: vec![recipe_serving(&person.id, &a.id, 1.0)],
            },
        )
        .await
        .unwrap();
        let inputs = specs
            .iter()
            .map(|(text, recipe, completed)| {
                let mut t = task(text);
                t.meal_ids = vec![meal.id.clone()];
                t.recipe_id = recipe.map(|r| match r {
                    "A" => a.id.clone(),
                    _ => b.id.clone(),
                });
                t.completed = Some(*completed);
                t
            })
            .collect();
        let session = PrepSessionService::create(db, session_dto(inputs))
            .await
            .unwrap();
        RecipeMealFixture {
            meal_id: meal.id,
            person_id: person.id,
            recipe_a: a.id,
            recipe_b: b.id,
            session_id: session.id,
        }
    }

    async fn switch_serving(db: &DatabaseConnection, f: &RecipeMealFixture, to: &str, n: f64) {
        MealService::update(
            db,
            f.meal_id.clone(),
            UpdateMealDto {
                date: None,
                meal_type: None,
                order_index: None,
                servings: Some(vec![recipe_serving(&f.person_id, to, n)]),
            },
        )
        .await
        .unwrap();
    }

    async fn task_meal_ids(db: &DatabaseConnection, f: &RecipeMealFixture) -> Vec<Vec<String>> {
        let session = PrepSessionService::get_by_id(db, &f.session_id)
            .await
            .unwrap()
            .unwrap();
        session.tasks.into_iter().map(|t| t.meal_ids).collect()
    }

    async fn meal_prep_states(db: &DatabaseConnection, f: &RecipeMealFixture) -> Vec<String> {
        let meal = MealService::get_by_id(db, f.meal_id.clone())
            .await
            .unwrap()
            .unwrap();
        let sessions = PrepSessionService::list_serving_meals(db, std::slice::from_ref(&meal.id))
            .await
            .unwrap();
        meal_prep(&meal, &sessions)
            .unwrap()
            .into_iter()
            .map(|s| s.state)
            .collect()
    }

    #[tokio::test]
    async fn changing_a_servings_recipe_detaches_a_completed_recipeless_task() {
        let db = setup_db().await;
        let f = recipe_meal_with_tasks(&db, &[("Chop onions", None, true)]).await;
        assert_eq!(meal_prep_states(&db, &f).await, ["prepped"]);

        switch_serving(&db, &f, &f.recipe_b, 1.0).await;

        assert_eq!(task_meal_ids(&db, &f).await, [Vec::<String>::new()]);
        assert_eq!(meal_prep_states(&db, &f).await, ["none_planned"]);
    }

    #[tokio::test]
    async fn changing_a_servings_recipe_detaches_tasks_for_the_departed_recipe() {
        let db = setup_db().await;
        let f = recipe_meal_with_tasks(
            &db,
            &[
                ("Bake A", Some("A"), false),
                ("Bake A early", Some("A"), true),
                ("Bake B", Some("B"), false),
            ],
        )
        .await;

        switch_serving(&db, &f, &f.recipe_b, 1.0).await;

        let ids = task_meal_ids(&db, &f).await;
        assert!(ids[0].is_empty() && ids[1].is_empty(), "{ids:?}");
        assert_eq!(ids[2], std::slice::from_ref(&f.meal_id));
    }

    #[tokio::test]
    async fn changing_a_servings_recipe_leaves_an_incomplete_recipeless_task_attached() {
        let db = setup_db().await;
        let f = recipe_meal_with_tasks(&db, &[("Chop onions", None, false)]).await;

        switch_serving(&db, &f, &f.recipe_b, 1.0).await;

        assert_eq!(task_meal_ids(&db, &f).await, [vec![f.meal_id.clone()]]);
        assert_eq!(meal_prep_states(&db, &f).await, ["not_prepped"]);
    }

    #[tokio::test]
    async fn changing_only_the_servings_count_leaves_tasks_attached() {
        let db = setup_db().await;
        let f = recipe_meal_with_tasks(
            &db,
            &[("Chop onions", None, true), ("Bake A", Some("A"), true)],
        )
        .await;

        switch_serving(&db, &f, &f.recipe_a, 2.5).await;

        let attached = vec![f.meal_id.clone()];
        assert_eq!(task_meal_ids(&db, &f).await, [attached.clone(), attached]);
        assert_eq!(meal_prep_states(&db, &f).await, ["prepped"]);
    }

    // A meal with the given servings plus one finished prep task that names no
    // recipe and covers the meal. Returns the meal id and the session id.
    async fn meal_with_finished_recipeless_task(
        db: &DatabaseConnection,
        servings: Vec<PersonServingDto>,
    ) -> (String, String) {
        let meal = MealService::create(
            db,
            CreateMealDto {
                date: "2026-12-28".to_string(),
                meal_type: MealType::Dinner,
                order_index: 2,
                servings,
            },
        )
        .await
        .unwrap();
        let mut t = task("Chop onions");
        t.meal_ids = vec![meal.id.clone()];
        t.completed = Some(true);
        let session = PrepSessionService::create(db, session_dto(vec![t]))
            .await
            .unwrap();
        (meal.id, session.id)
    }

    async fn replace_servings(
        db: &DatabaseConnection,
        meal_id: &str,
        servings: Vec<PersonServingDto>,
    ) {
        MealService::update(
            db,
            meal_id.to_string(),
            UpdateMealDto {
                date: None,
                meal_type: None,
                order_index: None,
                servings: Some(servings),
            },
        )
        .await
        .unwrap();
    }

    async fn stored_task_meals(db: &DatabaseConnection, session_id: &str) -> Vec<String> {
        PrepSessionService::get_by_id(db, session_id)
            .await
            .unwrap()
            .unwrap()
            .tasks
            .remove(0)
            .meal_ids
    }

    async fn two_recipes_and_people(db: &DatabaseConnection) -> (String, String, String, String) {
        let alice = PersonService::create(db, test_person_dto("Alice"))
            .await
            .unwrap();
        let bob = PersonService::create(db, test_person_dto("Bob"))
            .await
            .unwrap();
        let a = RecipeService::create(db, test_recipe_dto("Recipe A"))
            .await
            .unwrap();
        let b = RecipeService::create(db, test_recipe_dto("Recipe B"))
            .await
            .unwrap();
        (alice.id, bob.id, a.id, b.id)
    }

    #[tokio::test]
    async fn swapping_one_of_two_shared_servings_detaches_a_completed_recipeless_task() {
        let db = setup_db().await;
        let (alice, bob, a, b) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) = meal_with_finished_recipeless_task(
            &db,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&bob, &a, 1.0),
            ],
        )
        .await;

        replace_servings(
            &db,
            &meal_id,
            vec![
                recipe_serving(&alice, &b, 1.0),
                recipe_serving(&bob, &a, 1.0),
            ],
        )
        .await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
        let meal = MealService::get_by_id(&db, meal_id).await.unwrap().unwrap();
        let sessions = PrepSessionService::list_serving_meals(&db, std::slice::from_ref(&meal.id))
            .await
            .unwrap();
        let states: Vec<String> = meal_prep(&meal, &sessions)
            .unwrap()
            .into_iter()
            .map(|s| s.state)
            .collect();
        assert!(states.iter().all(|s| s != "prepped"), "{states:?}");
    }

    #[tokio::test]
    async fn adding_a_second_recipe_detaches_a_completed_recipeless_task() {
        let db = setup_db().await;
        let (alice, _, a, b) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) =
            meal_with_finished_recipeless_task(&db, vec![recipe_serving(&alice, &a, 1.0)]).await;

        replace_servings(
            &db,
            &meal_id,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&alice, &b, 1.0),
            ],
        )
        .await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
    }

    #[tokio::test]
    async fn changing_an_adhoc_serving_to_a_recipe_detaches_a_completed_recipeless_task() {
        let db = setup_db().await;
        let (alice, _, a, _) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) = meal_with_finished_recipeless_task(
            &db,
            vec![PersonServingDto::Adhoc {
                person_id: alice.clone(),
                adhoc_items: vec![],
                notes: None,
            }],
        )
        .await;

        replace_servings(&db, &meal_id, vec![recipe_serving(&alice, &a, 1.0)]).await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
    }

    #[tokio::test]
    async fn unreadable_stored_servings_detach_a_completed_recipeless_task() {
        let db = setup_db().await;
        let (alice, _, a, _) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) =
            meal_with_finished_recipeless_task(&db, vec![recipe_serving(&alice, &a, 1.0)]).await;
        let mut row = fewd_lib::entities::meal::Entity::find_by_id(meal_id.clone())
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .into_active_model();
        row.servings = Set("not json".to_string());
        sea_orm::ActiveModelTrait::update(row, &db).await.unwrap();

        replace_servings(&db, &meal_id, vec![recipe_serving(&alice, &a, 1.0)]).await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
    }

    fn adhoc_serving(person_id: &str, item: &str) -> PersonServingDto {
        PersonServingDto::Adhoc {
            person_id: person_id.to_string(),
            adhoc_items: vec![fewd_lib::dto::IngredientDto {
                name: item.to_string(),
                prep: None,
                amount: fewd_lib::dto::IngredientAmountDto::Single { value: 1.0 },
                unit: "cup".to_string(),
                notes: None,
                or_alternative: None,
            }],
            notes: None,
        }
    }

    // A meal with the given servings plus one finished task for it, with the
    // given recipe and people. Returns the meal id and the session id.
    async fn meal_with_finished_task(
        db: &DatabaseConnection,
        servings: Vec<PersonServingDto>,
        recipe_id: Option<&str>,
        person_ids: Vec<String>,
    ) -> (String, String) {
        let meal = MealService::create(
            db,
            CreateMealDto {
                date: "2026-12-28".to_string(),
                meal_type: MealType::Dinner,
                order_index: 2,
                servings,
            },
        )
        .await
        .unwrap();
        let mut t = task("Prep");
        t.meal_ids = vec![meal.id.clone()];
        t.recipe_id = recipe_id.map(str::to_string);
        t.person_ids = person_ids;
        t.completed = Some(true);
        let session = PrepSessionService::create(db, session_dto(vec![t]))
            .await
            .unwrap();
        (meal.id, session.id)
    }

    #[tokio::test]
    async fn adding_a_person_to_a_prepped_recipe_detaches_its_finished_task() {
        let db = setup_db().await;
        let (alice, bob, a, _) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) =
            meal_with_finished_task(&db, vec![recipe_serving(&alice, &a, 1.0)], Some(&a), vec![])
                .await;

        replace_servings(
            &db,
            &meal_id,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&bob, &a, 1.0),
            ],
        )
        .await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
    }

    #[tokio::test]
    async fn changing_an_adhoc_servings_items_detaches_its_finished_task() {
        let db = setup_db().await;
        let (alice, _, _, _) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) =
            meal_with_finished_task(&db, vec![adhoc_serving(&alice, "rice")], None, vec![]).await;

        replace_servings(&db, &meal_id, vec![adhoc_serving(&alice, "pasta")]).await;

        assert!(stored_task_meals(&db, &session_id).await.is_empty());
    }

    #[tokio::test]
    async fn removing_a_person_leaves_finished_tasks_attached() {
        let db = setup_db().await;
        let (alice, bob, a, _) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) = meal_with_finished_task(
            &db,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&bob, &a, 1.0),
            ],
            None,
            vec![],
        )
        .await;

        replace_servings(&db, &meal_id, vec![recipe_serving(&alice, &a, 1.0)]).await;

        assert_eq!(stored_task_meals(&db, &session_id).await, [meal_id]);
    }

    #[tokio::test]
    async fn a_person_specific_finished_task_survives_another_persons_swap() {
        let db = setup_db().await;
        let (alice, bob, a, b) = two_recipes_and_people(&db).await;
        let (meal_id, session_id) = meal_with_finished_task(
            &db,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&bob, &a, 1.0),
            ],
            None,
            vec![alice.clone()],
        )
        .await;

        replace_servings(
            &db,
            &meal_id,
            vec![
                recipe_serving(&alice, &a, 1.0),
                recipe_serving(&bob, &b, 1.0),
            ],
        )
        .await;

        assert_eq!(stored_task_meals(&db, &session_id).await, [meal_id]);
    }

    #[tokio::test]
    async fn a_duplicated_task_keeps_completion_only_when_every_copy_was_done() {
        let db = setup_db().await;
        let make = |completed: bool| {
            let mut t = task("Chop onions");
            t.completed = Some(completed);
            t
        };
        // The first copy is done and the second is not; one copy is resent.
        let mixed = PrepSessionService::create(&db, session_dto(vec![make(true), make(false)]))
            .await
            .unwrap();
        let updated =
            PrepSessionService::update(&db, mixed.id, tasks_update(vec![task("Chop onions")]))
                .await
                .unwrap();
        assert_eq!(done(&updated), [false]);

        // Both copies are done; one copy is resent.
        let both = PrepSessionService::create(&db, session_dto(vec![make(true), make(true)]))
            .await
            .unwrap();
        let updated =
            PrepSessionService::update(&db, both.id, tasks_update(vec![task("Chop onions")]))
                .await
                .unwrap();
        assert_eq!(done(&updated), [true]);

        // Resending both copies keeps each one's own state.
        let kept = PrepSessionService::create(&db, session_dto(vec![make(true), make(false)]))
            .await
            .unwrap();
        let updated = PrepSessionService::update(
            &db,
            kept.id,
            tasks_update(vec![task("Chop onions"), task("Chop onions")]),
        )
        .await
        .unwrap();
        assert_eq!(done(&updated), [true, false]);
    }

    #[tokio::test]
    async fn set_task_completed_toggles_and_returns_the_stored_task() {
        let db = setup_db().await;
        let created = PrepSessionService::create(&db, session_dto(vec![task("Bake")]))
            .await
            .unwrap();
        let id = created.tasks[0].id.clone();

        let completed = PrepSessionService::set_task_completed(&db, &id, true)
            .await
            .unwrap();
        assert_eq!(completed.id, id);
        assert!(completed.completed_at.is_some());
        let stored = prep_task::Entity::find_by_id(id.clone())
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.completed_at, completed.completed_at);

        let again = PrepSessionService::set_task_completed(&db, &id, true)
            .await
            .unwrap();
        assert_eq!(again.completed_at, completed.completed_at);

        let cleared = PrepSessionService::set_task_completed(&db, &id, false)
            .await
            .unwrap();
        assert_eq!(cleared.completed_at, None);
        let stored = prep_task::Entity::find_by_id(id.clone())
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.completed_at, None);

        assert!(PrepSessionService::set_task_completed(&db, "missing", true)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn update_without_tasks_leaves_the_task_list_alone() {
        let db = setup_db().await;
        let created =
            PrepSessionService::create(&db, session_dto(vec![task("First"), task("Second")]))
                .await
                .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[1].id, true)
            .await
            .unwrap();

        let updated = PrepSessionService::update(
            &db,
            created.id.clone(),
            UpdatePrepSessionDto {
                title: Some("Renamed".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(updated.title, "Renamed");
        assert_eq!(texts(&updated), ["First", "Second"]);
        assert_eq!(done(&updated), [false, true]);
        let ids: Vec<_> = updated.tasks.iter().map(|t| t.id.clone()).collect();
        let original: Vec<_> = created.tasks.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, original);
    }

    #[tokio::test]
    async fn duplicate_task_text_carries_completion_one_for_one() {
        let db = setup_db().await;
        let created =
            PrepSessionService::create(&db, session_dto(vec![task("Chop"), task("Chop")]))
                .await
                .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();

        let updated = PrepSessionService::update(
            &db,
            created.id,
            tasks_update(vec![task("Chop"), task("Chop")]),
        )
        .await
        .unwrap();

        assert_eq!(
            updated
                .tasks
                .iter()
                .filter(|t| t.completed_at.is_some())
                .count(),
            1
        );
        assert_eq!(done(&updated), [true, false]);
    }

    #[tokio::test]
    async fn same_text_tasks_for_different_meals_keep_their_own_completion_when_reordered() {
        let db = setup_db().await;
        let monday = make_meal(&db, "2026-12-28").await;
        let tuesday = make_meal(&db, "2026-12-29").await;
        let for_meal = |meal: &String| {
            let mut t = task("Chop onions");
            t.meal_ids = vec![meal.clone()];
            t
        };
        let created = PrepSessionService::create(
            &db,
            session_dto(vec![for_meal(&monday), for_meal(&tuesday)]),
        )
        .await
        .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();

        let updated = PrepSessionService::update(
            &db,
            created.id.clone(),
            tasks_update(vec![for_meal(&tuesday), for_meal(&monday)]),
        )
        .await
        .unwrap();

        assert_eq!(updated.tasks[0].meal_ids, [tuesday]);
        assert_eq!(done(&updated), [false, true]);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done(&stored), [false, true]);
    }

    #[tokio::test]
    async fn changing_a_completed_tasks_meals_drops_its_completion() {
        let db = setup_db().await;
        let monday = make_meal(&db, "2026-12-28").await;
        let tuesday = make_meal(&db, "2026-12-29").await;
        let mut original = task("Chop onions");
        original.meal_ids = vec![monday.clone()];
        let created = PrepSessionService::create(&db, session_dto(vec![original]))
            .await
            .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();

        let mut moved = task("Chop onions");
        moved.meal_ids = vec![monday, tuesday];
        let updated =
            PrepSessionService::update(&db, created.id.clone(), tasks_update(vec![moved]))
                .await
                .unwrap();

        assert_eq!(done(&updated), [false]);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done(&stored), [false]);
    }

    #[tokio::test]
    async fn reordering_a_tasks_meal_ids_keeps_its_completion() {
        let db = setup_db().await;
        let monday = make_meal(&db, "2026-12-28").await;
        let tuesday = make_meal(&db, "2026-12-29").await;
        let mut original = task("Chop onions");
        original.meal_ids = vec![monday.clone(), tuesday.clone()];
        let created = PrepSessionService::create(&db, session_dto(vec![original]))
            .await
            .unwrap();
        PrepSessionService::set_task_completed(&db, &created.tasks[0].id, true)
            .await
            .unwrap();

        let mut reordered = task("Chop onions");
        reordered.meal_ids = vec![tuesday, monday];
        let updated =
            PrepSessionService::update(&db, created.id.clone(), tasks_update(vec![reordered]))
                .await
                .unwrap();

        assert_eq!(done(&updated), [true]);
        let stored = PrepSessionService::get_by_id(&db, &created.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done(&stored), [true]);
    }

    #[tokio::test]
    async fn list_queries_filter_by_date_and_by_served_meal() {
        let db = setup_db().await;
        let meal = make_meal(&db, "2026-12-28").await;
        let mut serving = task("Cook for meal");
        serving.meal_ids = vec![meal.clone()];
        let mut early = session_dto(vec![serving, task("Other")]);
        early.date = "2026-12-20".to_string();
        let early = PrepSessionService::create(&db, early).await.unwrap();
        let late = PrepSessionService::create(&db, session_dto(vec![task("Unrelated")]))
            .await
            .unwrap();

        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let ranged = PrepSessionService::list_for_date_range(&db, day(20), day(27))
            .await
            .unwrap();
        assert_eq!(
            ranged.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            [early.id.clone(), late.id.clone()]
        );
        let narrow = PrepSessionService::list_for_date_range(&db, day(21), day(27))
            .await
            .unwrap();
        assert_eq!(narrow.len(), 1);
        assert_eq!(texts(&narrow[0]), ["Unrelated"]);

        let serving_meal = PrepSessionService::list_serving_meals(&db, &[meal])
            .await
            .unwrap();
        assert_eq!(serving_meal.len(), 1);
        assert_eq!(serving_meal[0].id, early.id);
        assert_eq!(texts(&serving_meal[0]), ["Cook for meal", "Other"]);
        assert!(PrepSessionService::list_serving_meals(&db, &[])
            .await
            .unwrap()
            .is_empty());
    }
}
