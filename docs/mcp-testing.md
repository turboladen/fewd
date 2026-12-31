# MCP Testing Scenarios

Copy-pasteable tool + params combos for exploratory testing of the fewd MCP server via the [MCP Inspector](../README.md#inspect-and-test-with-mcp-inspector).

**This is not a substitute for the automated test suite.** Service-layer correctness lives in `server/tests/service_tests.rs`; transport plumbing lives in `server/tests/mcp_auth_plumbing_test.rs`. Use this doc to:

- Sanity-check tool behavior against a running server before opening a PR
- Diagnose a failing automated test by reproducing the call by hand
- Sketch a new tool's UX during development

If you find yourself running the same scenario manually more than twice, promote it to an automated test.

## Prerequisites

- `just dev` is running (server at `http://localhost:3000`).
- A token has been provisioned for an active family member (Settings → _Provision token_).
- Inspector is connected: Streamable HTTP, `http://localhost:3000/mcp`, Bearer = the token.
- Some recipes / people / meals exist in the DB so list-shaped tools return data. The sample family the server seeds into an empty `data/fewd.db` under `just dev` gives you a working baseline.

## Tool catalog

### `whoami`

Smoke test the auth chain.

**Happy path:**

```json
{}
```

Expect: `"Hello, <name>. You are authenticated with fewd."` — confirms the bearer middleware resolved the token to the right person.

**Failure mode to watch for:** if the response says any name other than the family member you provisioned the token for, the token-resolution path is broken — file a bug.

---

### `list_curated_recipes`

Bounded shortlist (≤30 unless the family has more than 30 favorites — favorites are never truncated).

**Happy path:**

```json
{}
```

Expect: a non-empty JSON array of `RecipeBrief` objects (slug, name, tags, total_time, etc.). The shape is favorites first, then most-recently-made, then top-rated, deduped.

**Edge case — over-cap rejection:** mark 501+ recipes as favorite (only worth doing if you're stress-testing). Expect a tool-level error citing the 500-row cap and the "mark fewer favorites" hint.

---

### `search_recipes`

The richest filter surface — most useful tool to exercise during development.

**Happy path — query substring:**

```json
{ "query": "chicken" }
```

Expect: recipes with "chicken" anywhere in the name (case-insensitive).

**Happy path — tags AND:**

```json
{ "tags": ["dinner", "easy"] }
```

Expect: only recipes tagged with both "dinner" AND "easy" (case-insensitive exact match per tag).

**Happy path — include substring (fewd-e7o):**

```json
{ "includes_ingredient_substrings": ["chicken"] }
```

Expect: recipes where some ingredient name contains "chicken." Try `"olive"` against your real catalog — should hit both "olive oil" and "olive" entries.

**Happy path — multi-substring AND:**

```json
{ "includes_ingredient_substrings": ["spam", "cheese"] }
```

Expect: only recipes with BOTH spam AND cheese as ingredients (possibly different ingredients per substring). If you have no such recipe, expect `[]` (empty array, not an error — see edge case below).

**Happy path — exclude by person dislikes:**

```json
{ "excludes_for_persons": ["Alice"], "tags": ["dinner"] }
```

Expect: dinner recipes that don't contain any of Alice's disliked ingredients. Names are case-insensitive.

**Happy path — composite filter:**

```json
{
  "tags": ["dinner"],
  "max_total_time_minutes": 30,
  "min_rating": 4.0,
  "includes_ingredient_substrings": ["chicken"]
}
```

Expect: ≤30-min dinner recipes rated ≥4 stars that include chicken in some ingredient. All filters AND together.

**Edge case — no-match returns empty, not error:**

```json
{ "includes_ingredient_substrings": ["zzzzzzz"] }
```

Expect: `[]` — empty array, success. Pinned by `search_filtered_includes_no_match_returns_empty_not_error`.

**Error path — bare call:**

```json
{}
```

Expect: tool-level error listing every accepted filter. The error message is the LLM's only path to discovering it needs to add a filter, so the wording matters.

**Error path — unknown person:**

```json
{ "excludes_for_persons": ["NotARealName"] }
```

Expect: tool-level error mentioning the unknown name AND pointing at `list_people`.

**Error path — blank person:**

```json
{ "tags": ["dinner"], "excludes_for_persons": ["Alice", "  "] }
```

Expect: tool-level error saying `excludes_for_persons entry #2` must not be empty. `{ "excludes_for_persons": ["  "] }` alone gets the same error for entry #1, not "requires at least one filter".

**Error path — wildcard-only query:**

```json
{ "query": "*" }
```

Expect: same bare-call error — `*` is normalized to "no query."

---

### `get_recipe`

Full record lookup by slug.

**Happy path:**

```json
{ "slug": "chicken-pot-pie" }
```

Expect: a `RecipeFull` object with ingredients, instructions, nutrition, parent slug if any.

**Error path — unknown slug:**

```json
{ "slug": "this-recipe-does-not-exist" }
```

Expect: tool-level error mentioning the missing slug AND pointing at `list_curated_recipes` / `search_recipes` for discovery.

**Error path — empty slug:**

```json
{ "slug": "   " }
```

Expect: tool-level error saying `slug` must not be empty or whitespace-only, NOT "no recipe with slug ''".

**Edge case — slug with whitespace / mixed case:**

```json
{ "slug": "  CHICKEN-Pot-Pie  " }
```

Expect: same result as the trimmed-lowercase form. The handler normalizes before lookup.

---

### `list_people`

**Happy path:**

```json
{}
```

Expect: array of active family members with dietary_goals, dislikes, favorites, notes, drink_preferences. The `mcp_token_hash` field MUST NOT appear — that's pinned by `mcp_token_service::tests::person_serialization_omits_mcp_token_hash`.

---

### `get_family_overview`

Markdown summary equivalent to the `fewd://family/overview` resource.

**Happy path:**

```json
{}
```

Expect: a markdown block (not JSON) summarizing every active family member's diet/dislikes/favorites/notes. Use this when planning meals — it's typically cheaper than `list_people` + per-person reasoning.

---

### `list_meals`

Date-range query.

**Happy path:**

```json
{ "start_date": "2026-05-01", "end_date": "2026-05-07" }
```

Expect: meals scheduled in that window, with assigned servings (who's eating which recipe and how many portions).

**Error path — invalid date format:**

```json
{ "start_date": "May 1, 2026", "end_date": "2026-05-07" }
```

Expect: tool-level error mentioning the offending field, the value, and the YYYY-MM-DD format.

**Error path — reversed range:**

```json
{ "start_date": "2026-05-07", "end_date": "2026-05-01" }
```

Expect: tool-level error explicitly calling out start > end. Without this, the service-layer SQL would silently return `[]` (indistinguishable from "no meals scheduled").

**Error path — over-wide range:**

```json
{ "start_date": "0001-01-01", "end_date": "9999-12-31" }
```

Expect: tool-level error citing the 366-day cap and the "Narrow" hint.

---

### `get_shopping_list`

Aggregated grocery list across meals in a date range.

**Happy path:**

```json
{ "start_date": "2026-05-01", "end_date": "2026-05-07" }
```

Expect: array of consolidated `ShoppingListItem` entries (ingredient name, total amount, unit, per-meal source list). Unit conversion happens server-side where compatible.

Same date-validation error paths as `list_meals`.

---

### `create_recipe`

State-changing. Be aware that calls land in the live DB — clean up afterward or use a throwaway dev DB.

**Happy path:**

```json
{
  "name": "Test Recipe",
  "source": "manual",
  "servings": 4,
  "instructions": "Stir.",
  "ingredients": [
    {
      "name": "test ingredient",
      "amount": { "kind": "single", "value": 1.0 },
      "unit": "cup"
    }
  ],
  "tags": ["test"]
}
```

Expect: the full created recipe with its auto-generated slug (probably `test-recipe`). Ingredient `amount` is a tagged union — use `{"kind": "single", "value": N}` for an exact amount or `{"kind": "range", "min": N, "max": M}` for a range.

**Happy path — extracted from a caption:**

```json
{
  "name": "Potato Crust Quiche",
  "source": "instagram",
  "servings": 2,
  "portion_size": { "value": 2, "unit": "slices" },
  "total_time": { "value": 65, "unit": "minutes" },
  "instructions": "1. Roast the potatoes.\n2. Press into a crust.\n3. Fill and bake.",
  "ingredients": [
    {
      "name": "baby potatoes, cut into 2cm cubes",
      "amount": { "kind": "single", "value": 500 },
      "unit": "g"
    },
    { "name": "spray oil", "amount": { "kind": "single", "value": 0 } }
  ],
  "nutrition_per_serving": {
    "calories": 475,
    "protein_grams": 31,
    "carbs_grams": 49,
    "fat_grams": 17
  },
  "tags": ["breakfast", "high-protein"]
}
```

Expect: the macros come back unchanged, and the first ingredient is stored as name "baby potatoes" with prep "cut into 2cm cubes". `search_recipes` with `{"tags": ["breakfast"]}` finds it.

**Error path — missing required field:**

```json
{
  "name": "Test Recipe",
  "servings": 4,
  "instructions": "Stir.",
  "ingredients": []
}
```

Expect: tool-level error naming the missing `source` field. Pinned by `lenient_parameters_extract_missing_required_field_captures_serde_error` (the contract that deserialize errors surface as tool-level errors rather than JSON-RPC protocol errors that get hidden by most MCP clients).

**Error path — blank instructions:**

```json
{
  "name": "Test Recipe",
  "source": "manual",
  "servings": 4,
  "instructions": "   ",
  "ingredients": []
}
```

Expect: tool-level error saying `instructions` must not be empty or whitespace-only, and no recipe created.

**Error path — zero servings:**

```json
{
  "name": "Test Recipe",
  "source": "manual",
  "servings": 0,
  "instructions": "Stir.",
  "ingredients": []
}
```

Expect: tool-level error citing "servings must be >= 1."

**Error path — unknown parent slug:**

```json
{
  "name": "Test Recipe",
  "source": "manual",
  "parent_recipe_slug": "this-recipe-does-not-exist",
  "servings": 4,
  "instructions": "Stir.",
  "ingredients": []
}
```

Expect: tool-level error mentioning the bad slug AND pointing at `search_recipes`.

---

### `read_recipe_page`

Read-only. The server fetches the page and returns its recipe text. The client extracts the recipe and saves it with `create_recipe`.

**Happy path:** pass the URL of a public recipe page.

```json
{ "url": "https://example.com/recipes/quiche" }
```

Expect: `source_url`, `truncated`, and `text`, which holds the page's schema.org recipe data when it has any and its visible text otherwise. No recipe is created, and no Anthropic API key is needed.

**Error path — private address:**

```json
{ "url": "http://192.168.1.1/recipe" }
```

Expect: tool-level error naming the host and saying private addresses are not allowed.

**Error path — page behind a login:** pass a page that needs a sign-in. Expect: a tool-level error, or text with no recipe in it, and Claude should ask for the pasted text or a screenshot.

---

### `update_recipe`

State-changing, and destructive in a way `create_recipe` is not — the list and block fields replace whole. Use a throwaway dev DB, and seed a recipe with tags, ingredients, and nutrition first (`create_recipe`) so you can see what survives an edit.

Substitute the slug of the recipe you seeded for `test-recipe` throughout.

**Happy path — partial update:**

```json
{
  "slug": "test-recipe",
  "servings": 6,
  "notes": "doubles well"
}
```

Expect: the full updated recipe with `servings: 6` and the new note. Every ingredient amount is rescaled from the seeded count to 6 servings (4 to 6 multiplies each by 1.5) and rounded to two decimals, so `get_shopping_list` quantities for meals using this recipe stay the same up to that rounding. Every other field you did not send — name, instructions, tags, nutrition — comes back exactly as it was.

Send `ingredients` alongside `servings` to set the amounts yourself; the list you send is stored as is, with no rescale. To correct a count that was recorded wrong, send the current ingredient list back unchanged with it.

**Rename keeps the slug:**

```json
{
  "slug": "test-recipe",
  "name": "Renamed Test Recipe"
}
```

Expect: `name` is the new one and `slug` is still `test-recipe`. Keep using the original slug for `get_recipe` / `create_meal` — a rename never re-derives it.

**Whole-blob replacement — this DELETES the ingredients you omit:**

```json
{
  "slug": "test-recipe",
  "ingredients": [
    {
      "name": "replacement ingredient",
      "amount": { "kind": "single", "value": 2.0 },
      "unit": "cup"
    }
  ]
}
```

Expect: the recipe now has exactly one ingredient. Anything that was there before is gone. Same for `tags`, `instructions`, and `nutrition_per_serving` — a `nutrition_per_serving` carrying only `calories` nulls protein, carbs, fat, and notes.

**Clearing a list:**

```json
{
  "slug": "test-recipe",
  "tags": []
}
```

Expect: `tags` is empty and the ingredients are untouched. `[]` is the only way to clear a list.

**Clearing a scalar with null:**

```json
{
  "slug": "test-recipe",
  "notes": null,
  "prep_time": null
}
```

Expect: `notes` and `prep_time` come back `null`, and `total_time` keeps its value, because a clear never moves the total. Null clears `description`, `notes`, `icon`, `portion_size`, `prep_time`, `cook_time`, and `total_time`. On any other field the tool accepts, it means the same as omitting it.

**Error path — blank string:**

```json
{ "slug": "test-recipe", "notes": "   " }
```

Expect: tool-level error saying `notes` must not be empty or whitespace-only and pointing at null to clear it. The stored notes are unchanged.

**Error path — blank instructions:**

```json
{ "slug": "test-recipe", "instructions": "" }
```

Expect: tool-level error saying `instructions` must not be empty or whitespace-only and pointing at omitting the field, because instructions cannot be cleared.

**Error path — unknown slug:**

```json
{ "slug": "this-recipe-does-not-exist", "servings": 6 }
```

Expect: tool-level error naming the bad slug and pointing at `list_curated_recipes` / `search_recipes` — the same message `create_meal` produces for an unresolvable recipe.

**Error path — empty slug:**

```json
{ "slug": "   ", "servings": 6 }
```

Expect: tool-level error saying `slug` must not be empty or whitespace-only, NOT "no recipe with slug ''".

**Error path — zero servings:**

```json
{ "slug": "test-recipe", "servings": 0 }
```

Expect: tool-level error citing "servings must be >= 1", and the recipe unchanged.

---

### `favorite_recipe`

State-changing, but single-column and reversible — the safest of the write tools to exercise. Seed a recipe first (`create_recipe`) and substitute its slug for `test-recipe` throughout.

**Happy path — favorite it:**

```json
{ "slug": "test-recipe", "is_favorite": true }
```

Expect: the same brief row `search_recipes` returns — slug, name, description, tags, icon, servings, total time, how many times it has been planned, when it was last planned, rating, is_favorite — with `is_favorite: true`. The brief row is deliberately smaller than `get_recipe`'s: it carries enough to confirm the write, not the ingredients or instructions.

Then call `list_curated_recipes`: the recipe now appears at the front of the shortlist. Favorites are listed first and are never truncated.

**Unfavorite it:**

```json
{ "slug": "test-recipe", "is_favorite": false }
```

Expect: `is_favorite: false`, and the recipe drops back out of the favorites tier of `list_curated_recipes`.

**Not a toggle — repeat the same call:**

```json
{ "slug": "test-recipe", "is_favorite": true }
```

Send this twice. Expect: `is_favorite: true` both times. A second call does not flip it back off. This is the difference from the web UI's star button, which toggles — here the value you send is the value you get, so the LLM never has to know the current state first.

**Pairs with the `search_recipes` filter:**

```json
{ "is_favorite": true }
```

Expect: `search_recipes` returns exactly the recipes you favorited above. `is_favorite` counts as a filter on its own, so this is not a rejected bare call.

**Nothing else changes:**

Call `get_recipe` on the slug before and after a `favorite_recipe` call. Expect: every other field — name, servings, ingredients, tags, nutrition, notes, rating — is identical. This tool writes one column.

**Error path — unknown slug:**

```json
{ "slug": "this-recipe-does-not-exist", "is_favorite": true }
```

Expect: tool-level error naming the bad slug and pointing at `list_curated_recipes` / `search_recipes` — the same message `update_recipe` and `create_meal` produce.

**Error path — empty slug:**

```json
{ "slug": "   ", "is_favorite": true }
```

Expect: tool-level error saying `slug` must not be empty or whitespace-only, NOT "no recipe with slug ''".

**Error path — missing `is_favorite`:**

```json
{ "slug": "test-recipe" }
```

Expect: tool-level error naming the missing field. `is_favorite` is required on purpose — a default would be `false`, so an omission would silently unfavorite the recipe instead of failing.

---

### `rate_recipe`

State-changing and single-column. Seed a recipe first and substitute its slug for `test-recipe`.

**Happy path:**

```json
{ "slug": "test-recipe", "rating": 5 }
```

Expect: the brief row with `rating: 5.0`.

**Fractional input rounds, and the response is the authority:**

```json
{ "slug": "test-recipe", "rating": 4.6 }
```

Expect: `rating: 5.0` — not 4.6. This is the case to watch when a user says "four and a half stars": tell them the number in the response, not the one they said, or you will report a rating that was never stored.

**The accept window is wider than "1 to 5" suggests.** Rounding is half-away-from-zero, so the raw value is accepted whenever `0.5 <= rating < 5.5`:

| Sent | Stored   |
| ---- | -------- |
| 0.49 | rejected |
| 0.5  | 1        |
| 4.5  | 5        |
| 5.49 | 5        |
| 5.5  | rejected |

Note the declared JSON schema advertises `minimum: 1, maximum: 5`, so a client that validates strictly will reject 0.5 before it reaches the server while a client that does not will see it stored as 1 star.

**Re-rating overwrites:**

Send `rating: 5`, then `rating: 3`. Expect: `rating: 3.0`. The last call wins; there is no averaging.

**Error path — out of range:**

```json
{ "slug": "test-recipe", "rating": 0 }
```

Expect: tool-level error citing "1 to 5", quoting the value **as you sent it**, and pointing at `unrate_recipe`. The stored rating is unchanged — verify with `get_recipe`. A `0` is not a clear; it is a rejected rating.

**Error paths — unknown and blank slug:** same two messages as `update_recipe` and `favorite_recipe`.

---

### `unrate_recipe`

Removes a rating entirely. It is the only way to clear a rating over MCP, because `update_recipe` does not accept `rating`, even as null. It is also the only one in the product: the web UI's star control cannot clear a rating either.

**Happy path:**

```json
{ "slug": "test-recipe" }
```

Expect: the brief row with `rating` absent (JSON `null`), not `0`.

**The interaction that justifies this tool existing.** Run these four steps in order:

1. `rate_recipe` with `{ "slug": "test-recipe", "rating": 4 }`
2. `search_recipes` with `{ "min_rating": 3 }` — the recipe **is** in the results
3. `unrate_recipe` with `{ "slug": "test-recipe" }`
4. `search_recipes` with `{ "min_rating": 3 }` again — the recipe is **gone**

An unrated recipe is excluded from every `min_rating` search rather than ranking at the bottom, because `rating >= 3` is never true for a NULL. So an unrated recipe and a 1-star recipe answer completely different queries, and without this tool a rating recorded wrong would permanently change which searches a recipe can answer.

**Idempotent:**

Call it twice, or on a recipe that was never rated. Expect: success both times, `rating` still absent.

**Nothing else changes:**

Favorite the recipe, rate it, then unrate it. Expect: `is_favorite` is still true and every content field is untouched. Clearing a rating is not a reset.

**Error paths — unknown and blank slug:** same two messages as `rate_recipe`.

---

### `create_meal`

State-changing. Schedules a meal on a date with per-person serving assignments.

**Happy path — recipe-based serving:**

```json
{
  "date": "2026-05-15",
  "meal_type": "Dinner",
  "servings": [
    {
      "kind": "recipe",
      "person_name": "Alice",
      "recipe_slug": "chicken-pot-pie",
      "servings_count": 1.0
    }
  ]
}
```

Expect: the created meal with the recipe and person resolved to their canonical forms. The MCP boundary normalizes `meal_type` casing — `"dinner"`, `"Dinner"`, and `"DINNER"` all work; the server stores the canonical Title Case form so the planner UI renders correctly (see `.claude/rules/cross-boundary.md`).

**Happy path — ad-hoc serving:**

```json
{
  "date": "2026-05-15",
  "meal_type": "Dinner",
  "servings": [
    {
      "kind": "adhoc",
      "person_name": "Alice",
      "items": [
        {
          "name": "leftovers",
          "amount": { "kind": "single", "value": 1.0 },
          "unit": "serving"
        }
      ]
    }
  ]
}
```

Expect: the meal with the ad-hoc ingredient list inline.

**Error path — unknown meal type:**

```json
{
  "date": "2026-05-15",
  "meal_type": "brunch",
  "servings": []
}
```

Expect: tool-level error listing the canonical types (Breakfast, Lunch, Dinner, Snack).

**Error path — unknown person:**

```json
{
  "date": "2026-05-15",
  "meal_type": "Dinner",
  "servings": [
    {
      "kind": "recipe",
      "person_name": "NotARealName",
      "recipe_slug": "any-slug",
      "servings_count": 1.0
    }
  ]
}
```

Expect: tool-level error mentioning the unknown name AND pointing at `list_people`.

**Error path — blank person or slug:** the same call with `"person_name": "  "` returns `serving #1: person_name must not be empty or whitespace-only`, and with a blank `recipe_slug` it returns `serving #1: recipe_slug must not be empty or whitespace-only`. Each names the missing field, so the caller fills it in rather than correcting a typo; the person error still points at `list_people` for valid names.

### `update_meal`

State-changing. Revises a scheduled meal, identified by the `id` that `list_meals` returns. Only the fields sent are written.

**Happy path — move a meal:**

```json
{ "id": "<meal id>", "date": "2026-05-16" }
```

Expect: the updated meal on the new date, with `meal_type`, `order_index`, and `servings` unchanged. `list_meals` over both dates agrees.

**Happy path — replace servings:**

```json
{
  "id": "<meal id>",
  "servings": [
    {
      "kind": "recipe",
      "person_name": "Alice",
      "recipe_slug": "chicken-pot-pie",
      "servings_count": 2.0
    }
  ]
}
```

Expect: the returned `servings` is exactly the list sent. `servings` replaces the stored list whole, so a serving left out of the call is gone.

**Error path — unknown id:** `{ "id": "no-such-meal" }` returns a tool-level error naming the id and pointing at `list_meals`.

**Error path — unknown recipe slug or person:** the same messages `create_meal` produces, pointing at `search_recipes` or `list_people`.

---

### `delete_meal`

State-changing and permanent. Removes a scheduled meal, identified by the `id` that `list_meals` returns.

**Happy path:**

```json
{ "id": "<meal id>" }
```

Expect: `{ "deleted": { ... } }` holding the meal as it was, with recipes and people resolved to slugs and names. `list_meals` over the meal's date no longer shows it.

**Error path — unknown id:** `{ "id": "no-such-meal" }` returns a tool-level error naming the id and pointing at `list_meals`. Deleting the same meal twice produces this error the second time.

### `create_prep_session`

State-changing. Schedules a prep session: a dated block of ordered tasks. Schedule a meal first so a task has a meal to cover.

**Happy path:**

```json
{
  "date": "2026-06-07",
  "title": "Sunday prep",
  "notes": "Bring jars",
  "tasks": [
    {
      "text": "Brown the beef",
      "duration_minutes": 15,
      "recipe_slug": "<recipe slug>",
      "meal_ids": ["<meal id>"],
      "person_names": ["<person>"]
    }
  ]
}
```

Expect: the stored session with an `id`, `skipped: false`, and each task in order with its own `id`, the `recipe_slug` and `person_names` as sent, and `completed: false`.

**Error path — unknown references:** an unknown `meal_ids` entry returns an error naming the id and pointing at `list_meals`; an unknown `recipe_slug` points at `search_recipes`; an unknown `person_names` entry points at `list_people`. Nothing is stored.

### `get_prep_session`

Read-only. `{ "id": "<session id>" }` returns the session and its tasks. A task whose recipe was deleted still appears, with `recipe_slug: null`. An unknown id returns an error pointing at `list_prep_sessions`.

### `list_prep_sessions`

Read-only. `{ "start_date": "2026-06-01", "end_date": "2026-06-07" }` returns the sessions dated in the inclusive range, by date, each with its tasks. A reversed range returns a tool-level error.

### `update_prep_session`

State-changing. Revises a session by `id`; only the fields sent are written.

**Happy path — record progress:** call `get_prep_session` for the task ids, then:

```json
{ "id": "<session id>", "complete_task_ids": ["<task id>", "<task id>"] }
```

Expect: exactly those tasks `completed: true`, every other task untouched, and every task id, recipe slug, person name and duration unchanged. `reopen_task_ids` marks tasks not complete again. A task id that is not in the session returns an error pointing at `get_prep_session` and changes nothing. Sending either id list together with `tasks`, or one id in both lists, returns a tool-level error.

**Happy path — change the plan:**

```json
{
  "id": "<session id>",
  "tasks": [
    {
      "text": "Brown the beef",
      "duration_minutes": 15,
      "recipe_slug": "<recipe slug>",
      "meal_ids": ["<meal id>"],
      "person_names": ["<person>"],
      "completed": true
    },
    { "text": "Chop the onions" }
  ]
}
```

Expect: `tasks` replaces the whole list and every task gets a new `id`. A task keeps its recipe, meal, person and duration links only if resent in the call. A task keeps its completion only when its text, recipe, meals and people are unchanged or `completed` is set.

**Happy path — skip:** `{ "id": "<session id>", "skipped": true }` returns `skipped: true` with the tasks unchanged; `false` brings it back.

**Error path:** a blank `notes` returns `notes must not be empty or whitespace-only`; `notes` cannot be cleared. An unknown id points at `list_prep_sessions`.

### `delete_prep_session`

State-changing and permanent. `{ "id": "<session id>" }` returns `{ "deleted": { ... } }` holding the session as it was. An unknown id, including a second delete of the same session, points at `list_prep_sessions`.

### `get_nutrition_summary`

Read-only. Adds up the planned nutrition per person and day. Set targets first with `update_person` (for example `{ "name": "<person>", "calorie_target": 2000 }`), and schedule a meal whose recipe has nutrition.

**Happy path:**

```json
{
  "start_date": "2026-05-25",
  "end_date": "2026-05-31",
  "person_names": ["<person>"]
}
```

Expect: an object `{ "days": [...], "unreadable_meals": [...] }`. `days` holds one row per person and day that has servings, with `totals` in whole numbers, `targets`, `remaining` (only for macros that have a target; negative means over) and `uncounted`. A serving of 0.5 of a 400 kcal recipe adds 200. Omit `person_names` to include everyone. `unreadable_meals` is always present and is an empty array when every meal could be read.

**Unreadable meals:** a meal whose stored servings cannot be parsed appears in `unreadable_meals` with `meal_id`, `date` and `meal_type`. These meals could not be read, so their servings are in nobody's totals and the days they fall on are incomplete.

**Uncounted servings:** a recipe without nutrition, a recipe that states only some macros, a deleted recipe, an ad-hoc serving and a recipe serving whose stored `servings_count` is zero, negative or not finite (the reason says to re-save the meal with `update_meal`) each appear in `uncounted` with `meal_id`, `meal_type`, `recipe_slug` and a one-sentence `reason`.

**Error path — unknown person:** `{ "start_date": "2026-05-25", "end_date": "2026-05-31", "person_names": ["Nobody"] }` returns a tool-level error pointing at `list_people`.

**Error path — bad dates:** the same messages as `list_meals`.

## Prompts

### `plan_meals_with_prep`

Fetch with `prompts/get` and `{ "start_date": "2026-06-08", "end_date": "2026-06-10" }`. Expect text whose first lines state `People:` (the caller), `Dates:` and `Meal types: breakfast, lunch`, followed by nine numbered steps.

**Argument rules:** `people` and `meal_types` are comma-separated, trimmed and case-insensitive, with duplicates collapsed. An unknown person, a meal type other than breakfast, lunch, dinner or snack, an empty list, a reversed range or a range over 14 days returns an `invalid_params` error that says how to fix it.

**Walk-through:** with two recipes and three days, set targets with `update_person`, `create_meal` per day with a `day_of_note`, read `get_nutrition_summary`, `create_prep_session` with `meal_ids` on every task, complete a task with `complete_task_ids`, then skip the session with `skipped`.

## When to upgrade a scenario to an automated test

Add an automated test (don't just keep it here) when:

- The scenario probes a contract — error-message contents, field-omission invariants (e.g. `mcp_token_hash` never on the wire), wire-format expectations.
- You've manually reproduced the same failure twice.
- The scenario covers a regression the team has hit before.

Add at the right layer:

- Service-layer correctness → `server/tests/service_tests.rs`
- Schema validation, normalization, Display contracts → `#[cfg(test)] mod tests` in `server/src/mcp/schemas/recipes.rs` (or sibling files)
- Tool handler plumbing (success/error path mapping, redaction) → `#[cfg(test)] mod tests` in `server/src/mcp/handler.rs`
- End-to-end transport (initialize → notifications/initialized → tools/call) → `server/tests/mcp_auth_plumbing_test.rs`

The Inspector is for the cases that aren't worth automating — first-time UX checks, exploratory poking, "does this _feel_ right."
