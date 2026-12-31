//! Identifier-translation tables shared between the read and write meal
//! tools. MCP exposes recipes and people by human-readable identifiers (slug,
//! name), but the DB stores UUIDs; these tables translate in both directions
//! without issuing N+1 queries across servings.

use std::collections::{HashMap, HashSet};

use sea_orm::DatabaseConnection;

use crate::services::normalize::person_name_key;
use crate::services::person_service::PersonService;
use crate::services::recipe_service::RecipeService;

/// Normalize a caller-supplied recipe slug for lookup. Returns `None` when
/// the slug is empty or whitespace-only, so the caller reports a missing
/// value instead of a failed lookup.
//
// Stored slugs are lowercase by construction (`migration::slug::slugify`), and
// SQLite compares TEXT with BINARY collation, so the lowercasing is what
// makes the documented "case-insensitive" contract true. The blank guard
// keeps the diagnostic honest: `"no recipe with slug ''"` describes a
// typo, and a blank slug is a missing value.
pub(super) fn normalize_slug(raw: &str) -> Option<String> {
    let key = slug_key(raw);
    (!key.is_empty()).then_some(key)
}

// The one slug normalization: `normalize_slug` and every `recipe_id_by_slug`
// key go through it, so a lookup and the table it probes cannot disagree.
fn slug_key(raw: &str) -> String {
    raw.trim().to_lowercase()
}

/// Lookup tables built once per meal tool call.
pub(super) struct MealLookups {
    /// person_id → display name.
    person_names: HashMap<String, String>,
    /// recipe_id → (slug, display name).
    recipe_info: HashMap<String, (String, String)>,
    /// Lowercased person name → person_id.
    person_id_by_name: HashMap<String, String>,
    /// Lowercased recipe slug → recipe_id.
    recipe_id_by_slug: HashMap<String, String>,
    /// Deactivated person_id → display name. Only the `*_including_inactive`
    /// methods read it, so the meal tools never see these people.
    inactive_person_names: HashMap<String, String>,
    /// Lowercased deactivated person name → person_id.
    inactive_person_id_by_name: HashMap<String, String>,
    /// Every lowercased active person name, including ambiguous ones that
    /// `person_id_by_name` drops.
    active_name_keys: HashSet<String>,
    /// Lowercased deactivated person names that two or more people share.
    ambiguous_inactive_keys: HashSet<String>,
}

impl MealLookups {
    /// Construct a lookup directly from in-memory vectors. Used by
    /// sibling-module tests that need a MealLookups without a database.
    /// Goes through the same ambiguity-detecting path as [`load`] so test
    /// behavior matches production.
    #[cfg(test)]
    pub(super) fn from_people_and_recipes(
        people: Vec<(String, String)>,          // (id, display name)
        recipes: Vec<(String, String, String)>, // (id, slug, display name)
    ) -> Self {
        let person_id_by_name = warn_and_collect_unambiguous(
            people
                .iter()
                .map(|(id, name)| (person_name_key(name), id.clone())),
            "person_name",
        );
        let recipe_id_by_slug = warn_and_collect_unambiguous(
            recipes
                .iter()
                .map(|(id, slug, _name)| (slug_key(slug), id.clone())),
            "recipe_slug",
        );
        let active_name_keys = people.iter().map(|(_, n)| person_name_key(n)).collect();
        let person_names = people.into_iter().collect();
        let recipe_info = recipes
            .into_iter()
            .map(|(id, slug, name)| (id, (slug, name)))
            .collect();
        Self {
            active_name_keys,
            ambiguous_inactive_keys: HashSet::new(),
            person_names,
            recipe_info,
            person_id_by_name,
            recipe_id_by_slug,
            inactive_person_names: HashMap::new(),
            inactive_person_id_by_name: HashMap::new(),
        }
    }

    /// Like [`from_people_and_recipes`](Self::from_people_and_recipes), with
    /// deactivated people as well.
    #[cfg(test)]
    pub(super) fn from_all_people_and_recipes(
        inactive_people: Vec<(String, String)>, // (id, display name)
        people: Vec<(String, String)>,
        recipes: Vec<(String, String, String)>,
    ) -> Self {
        let mut lookups = Self::from_people_and_recipes(people, recipes);
        lookups.inactive_person_id_by_name = warn_and_collect_unambiguous(
            inactive_people
                .iter()
                .map(|(id, name)| (person_name_key(name), id.clone())),
            "inactive_person_name",
        );
        lookups.ambiguous_inactive_keys =
            ambiguous_keys(inactive_people.iter().map(|(_, n)| person_name_key(n)));
        lookups.inactive_person_names = inactive_people.into_iter().collect();
        lookups
    }

    pub(super) async fn load(db: &DatabaseConnection) -> Result<Self, sea_orm::DbErr> {
        let people = PersonService::get_all(db).await?;
        let inactive = PersonService::get_inactive(db).await?;
        let recipes = RecipeService::get_all(db).await?;

        let person_id_by_name = warn_and_collect_unambiguous(
            people
                .iter()
                .map(|p| (person_name_key(&p.name), p.id.clone())),
            "person_name",
        );
        let recipe_id_by_slug = warn_and_collect_unambiguous(
            recipes.iter().map(|r| (slug_key(&r.slug), r.id.clone())),
            "recipe_slug",
        );
        let inactive_person_id_by_name = warn_and_collect_unambiguous(
            inactive
                .iter()
                .map(|p| (person_name_key(&p.name), p.id.clone())),
            "inactive_person_name",
        );
        let ambiguous_inactive_keys =
            ambiguous_keys(inactive.iter().map(|p| person_name_key(&p.name)));
        let active_name_keys = people.iter().map(|p| person_name_key(&p.name)).collect();
        let inactive_person_names = inactive.into_iter().map(|p| (p.id, p.name)).collect();
        let person_names = people.into_iter().map(|p| (p.id, p.name)).collect();
        let recipe_info = recipes
            .into_iter()
            .map(|r| (r.id, (r.slug, r.name)))
            .collect();
        Ok(Self {
            person_names,
            recipe_info,
            person_id_by_name,
            recipe_id_by_slug,
            inactive_person_names,
            inactive_person_id_by_name,
            active_name_keys,
            ambiguous_inactive_keys,
        })
    }

    /// Display name for a person by id, or `None` if the person has been
    /// deactivated since the meal was scheduled.
    pub(super) fn person_display_name(&self, id: &str) -> Option<&str> {
        self.person_names.get(id).map(String::as_str)
    }

    /// Display name for a person by id whether or not the person is active,
    /// or `None` if no person has the id.
    pub(super) fn person_name_including_inactive(&self, id: &str) -> Option<&str> {
        self.person_display_name(id)
            .or_else(|| self.inactive_person_names.get(id).map(String::as_str))
    }

    /// (slug, display name) for a recipe by id, or `None` if the recipe
    /// was deleted since the meal was scheduled.
    pub(super) fn recipe_display(&self, id: &str) -> Option<(&str, &str)> {
        self.recipe_info
            .get(id)
            .map(|(slug, name)| (slug.as_str(), name.as_str()))
    }

    /// Resolve a human-provided person name (case- and whitespace-insensitive)
    /// to its UUID, or `None` if no active family member matches.
    pub(super) fn person_id_for_name(&self, name: &str) -> Option<&str> {
        self.person_id_by_name
            .get(person_name_key(name).as_str())
            .map(String::as_str)
    }

    /// Resolve a person name to its UUID, preferring an active person and
    /// falling back to a deactivated one. It is `None` when no person matches
    /// or the name is ambiguous among the deactivated people.
    pub(super) fn person_id_for_name_including_inactive(&self, name: &str) -> Option<&str> {
        let key = person_name_key(name);
        // A name any active person has never reaches the inactive people, even
        // when it is ambiguous among the active ones and so resolves to nothing.
        if self.active_name_keys.contains(&key) {
            return self.person_id_for_name(name);
        }
        self.inactive_person_id_by_name
            .get(key.as_str())
            .map(String::as_str)
    }

    /// Whether the name is shared by two or more deactivated people.
    /// It is false when an active person has the name too.
    pub(super) fn is_ambiguous_inactive_name(&self, name: &str) -> bool {
        let key = person_name_key(name);
        !self.active_name_keys.contains(&key) && self.ambiguous_inactive_keys.contains(&key)
    }

    /// Resolve a recipe slug (case- and whitespace-insensitive) to its UUID,
    /// or `None` if no recipe matches.
    pub(super) fn recipe_id_for_slug(&self, slug: &str) -> Option<&str> {
        self.recipe_id_by_slug
            .get(slug_key(slug).as_str())
            .map(String::as_str)
    }
}

/// The keys that occur more than once.
fn ambiguous_keys(keys: impl IntoIterator<Item = String>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut repeated = HashSet::new();
    for key in keys {
        if !seen.insert(key.clone()) {
            repeated.insert(key);
        }
    }
    repeated
}

/// Collect `(normalized_key, id)` pairs into a `HashMap`, dropping any keys
/// that two-or-more different ids resolve to. Logs a `tracing::warn!` for
/// each ambiguous key so the operator can see + clean up the data.
///
/// Mirrors the fail-closed posture of `PersonService::find_active_by_name`:
/// when the data is ambiguous, we'd rather refuse to resolve at all than
/// silently pick whichever entry happened to win the `HashMap` overwrite
/// race. Callers (`person_id_for_name`, `recipe_id_for_slug`) will then
/// return `None`, and the meal-write path surfaces that as a clear
/// `invalid_params` error pointing the LLM at the discovery tool.
fn warn_and_collect_unambiguous(
    pairs: impl IntoIterator<Item = (String, String)>,
    kind: &'static str,
) -> HashMap<String, String> {
    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in pairs {
        groups.entry(k).or_default().push(v);
    }
    groups
        .into_iter()
        .filter_map(|(key, ids)| match ids.len() {
            1 => Some((key, ids.into_iter().next().expect("len() == 1"))),
            n => {
                tracing::warn!(
                    kind,
                    normalized_key = %key,
                    matched_ids = ?ids,
                    match_count = n,
                    "MealLookups: ambiguous {kind}; refusing to resolve at meal-time. \
                     Edit one of the duplicates so they're distinguishable."
                );
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::MealLookups;
    use std::collections::{HashMap, HashSet};

    fn mk_lookups() -> MealLookups {
        let mut person_names = HashMap::new();
        person_names.insert("p1".into(), "Alice".into());
        let mut recipe_info = HashMap::new();
        recipe_info.insert(
            "r1".into(),
            ("carbonara".to_string(), "Carbonara".to_string()),
        );
        let mut person_id_by_name = HashMap::new();
        person_id_by_name.insert("alice".into(), "p1".into());
        let mut recipe_id_by_slug = HashMap::new();
        recipe_id_by_slug.insert("carbonara".into(), "r1".into());
        MealLookups {
            person_names,
            recipe_info,
            person_id_by_name,
            recipe_id_by_slug,
            inactive_person_names: HashMap::new(),
            inactive_person_id_by_name: HashMap::new(),
            active_name_keys: ["alice".to_string()].into(),
            ambiguous_inactive_keys: HashSet::new(),
        }
    }

    #[test]
    fn person_id_for_name_is_case_insensitive() {
        let l = mk_lookups();
        assert_eq!(l.person_id_for_name("Alice"), Some("p1"));
        assert_eq!(l.person_id_for_name("  ALICE  "), Some("p1"));
        assert_eq!(l.person_id_for_name("Bob"), None);
    }

    #[test]
    fn recipe_id_for_slug_is_case_insensitive() {
        let l = mk_lookups();
        assert_eq!(l.recipe_id_for_slug("Carbonara"), Some("r1"));
        assert_eq!(l.recipe_id_for_slug("carbonara"), Some("r1"));
        assert_eq!(l.recipe_id_for_slug("ghost"), None);
    }

    #[test]
    fn normalize_slug_trims_lowercases_and_rejects_blanks() {
        assert_eq!(
            super::normalize_slug("  Carbonara "),
            Some("carbonara".to_string())
        );
        for blank in ["", "   ", "\t\n"] {
            assert_eq!(super::normalize_slug(blank), None, "{blank:?}");
        }
        assert_eq!(mk_lookups().recipe_id_for_slug("  CARBONARA "), Some("r1"));
    }

    #[test]
    fn from_people_and_recipes_drops_ambiguous_person_names() {
        // Two different person ids whose names normalize to the same key.
        // Both display-name lookups should still work (id → name is fine),
        // but the reverse name → id lookup must refuse to resolve.
        let lookups = MealLookups::from_people_and_recipes(
            vec![
                ("p1".into(), "Alice".into()),
                ("p2".into(), "  ALICE  ".into()),
            ],
            vec![],
        );
        assert_eq!(lookups.person_display_name("p1"), Some("Alice"));
        assert_eq!(lookups.person_display_name("p2"), Some("  ALICE  "));
        assert_eq!(
            lookups.person_id_for_name("alice"),
            None,
            "ambiguous person_name must not resolve"
        );
    }

    #[test]
    fn from_people_and_recipes_drops_ambiguous_recipe_slugs() {
        let lookups = MealLookups::from_people_and_recipes(
            vec![],
            vec![
                ("r1".into(), "carbonara".into(), "Carbonara".into()),
                ("r2".into(), "  CARBONARA  ".into(), "Carbonara".into()),
            ],
        );
        assert_eq!(
            lookups.recipe_id_for_slug("carbonara"),
            None,
            "ambiguous recipe_slug must not resolve"
        );
    }

    #[test]
    fn from_people_and_recipes_keeps_unambiguous_entries() {
        // Make sure the ambiguity-detection doesn't drop cleanly distinct rows.
        let lookups = MealLookups::from_people_and_recipes(
            vec![("p1".into(), "Alice".into()), ("p2".into(), "Bob".into())],
            vec![],
        );
        assert_eq!(lookups.person_id_for_name("Alice"), Some("p1"));
        assert_eq!(lookups.person_id_for_name("Bob"), Some("p2"));
    }

    #[test]
    fn display_lookups_return_none_for_unknown_ids() {
        let l = mk_lookups();
        assert_eq!(l.person_display_name("p1"), Some("Alice"));
        assert_eq!(l.person_display_name("missing"), None);
        assert_eq!(l.recipe_display("r1"), Some(("carbonara", "Carbonara")));
        assert_eq!(l.recipe_display("missing"), None);
    }

    #[test]
    fn inactive_people_resolve_only_through_the_including_inactive_methods() {
        let lookups = MealLookups::from_all_people_and_recipes(
            vec![("p2".into(), "Bob".into())],
            vec![("p1".into(), "Alice".into())],
            vec![],
        );
        assert_eq!(lookups.person_id_for_name("Bob"), None);
        assert_eq!(lookups.person_display_name("p2"), None);
        assert_eq!(
            lookups.person_id_for_name_including_inactive("bob"),
            Some("p2")
        );
        assert_eq!(lookups.person_name_including_inactive("p2"), Some("Bob"));
        assert_eq!(
            lookups.person_id_for_name_including_inactive("Alice"),
            Some("p1")
        );
        assert_eq!(lookups.person_name_including_inactive("missing"), None);
    }

    #[test]
    fn ambiguous_active_name_does_not_fall_through_to_an_inactive_person() {
        let lookups = MealLookups::from_all_people_and_recipes(
            vec![("p3".into(), "Sam".into())],
            vec![("p1".into(), "Sam".into()), ("p2".into(), "sam".into())],
            vec![],
        );
        assert_eq!(lookups.person_id_for_name_including_inactive("Sam"), None);
        assert!(!lookups.is_ambiguous_inactive_name("Sam"));
    }
}
