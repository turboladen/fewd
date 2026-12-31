//! The `plan_meals_with_prep` prompt body.
//!
//! The functions here take plain values and do no I/O, so the wording and the
//! argument rules are testable without a database. The `#[prompt]` wiring in
//! `prompts/mod.rs` loads the active people and passes them in.

use std::fmt::Write as _;

use chrono::NaiveDate;

use crate::dto::MealType;
use crate::mcp::schemas::validate_date_yyyy_mm_dd;
use crate::mcp::schemas::PlanMealsWithPrepArgs;
use crate::services::normalize::person_name_key;

/// The longest range, in days, the prompt plans in one conversation.
pub(crate) const MAX_SPAN_DAYS: i64 = 14;

/// The arguments after validation, as the rendered prompt states them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PlanRequest {
    pub start: NaiveDate,
    pub end: NaiveDate,
    /// Canonical names of the people to plan for. Empty when nobody was named
    /// and nobody is signed in, so the model must ask.
    pub people: Vec<String>,
    pub meal_types: Vec<MealType>,
}

impl PlanRequest {
    fn day_count(&self) -> i64 {
        (self.end - self.start).num_days() + 1
    }
}

/// Validate the prompt arguments.
///
/// `active_names` are the canonical names of the active family members and
/// `signed_in` is the authenticated person's name, when there is one. Every
/// error message is written for the person filling in the prompt form.
pub(crate) fn resolve(
    args: &PlanMealsWithPrepArgs,
    active_names: &[String],
    signed_in: Option<&str>,
) -> Result<PlanRequest, String> {
    // The meal tools' own date check, so the prompt never renders a range
    // that `list_meals` and `create_meal` would refuse.
    let start =
        validate_date_yyyy_mm_dd(&args.start_date, "start_date").map_err(|e| e.to_string())?;
    let end = validate_date_yyyy_mm_dd(&args.end_date, "end_date").map_err(|e| e.to_string())?;
    if start > end {
        return Err(format!(
            "start_date {start} is after end_date {end}. Swap them so the range runs forward."
        ));
    }
    if (end - start).num_days() + 1 > MAX_SPAN_DAYS {
        return Err(format!(
            "{start} to {end} spans more than {MAX_SPAN_DAYS} days. Plan in shorter ranges of at most {MAX_SPAN_DAYS} days."
        ));
    }

    let people = match args.people.as_deref() {
        Some(raw) => resolve_people(raw, active_names)?,
        None => signed_in.map(str::to_string).into_iter().collect(),
    };
    // Cleaning a name for the prompt text could turn it into another person's
    // name, so a name that cleaning would change is refused.
    if let Some(name) = people.iter().find(|n| one_line(n) != **n) {
        return Err(format!(
            "the name of '{}' holds a control character or repeated spaces, which the prompt cannot show safely. Rename that person on the Family page, then run the prompt again.",
            one_line(name)
        ));
    }
    let meal_types = resolve_meal_types(args.meal_types.as_deref())?;
    Ok(PlanRequest {
        start,
        end,
        people,
        meal_types,
    })
}

fn split_list(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn clean_names(names: &[String]) -> String {
    names
        .iter()
        .map(|n| one_line(n))
        .collect::<Vec<_>>()
        .join(", ")
}

fn resolve_people(raw: &str, active_names: &[String]) -> Result<Vec<String>, String> {
    let mut people: Vec<String> = Vec::new();
    for requested in split_list(raw) {
        let key = person_name_key(requested);
        let Some(canonical) = active_names.iter().find(|n| person_name_key(n) == key) else {
            return Err(format!(
                "no active family member named '{}'. Valid names: {}.",
                one_line(requested),
                clean_names(active_names)
            ));
        };
        if !people.contains(canonical) {
            people.push(canonical.clone());
        }
    }
    if people.is_empty() {
        return Err(format!(
            "people has no names in it. Name at least one of: {}, or leave it blank to plan for yourself.",
            clean_names(active_names)
        ));
    }
    Ok(people)
}

fn resolve_meal_types(raw: Option<&str>) -> Result<Vec<MealType>, String> {
    let Some(raw) = raw else {
        return Ok(vec![MealType::Breakfast, MealType::Lunch]);
    };
    let mut types: Vec<MealType> = Vec::new();
    for requested in split_list(raw) {
        let parsed: MealType = requested.parse().map_err(|_| {
            format!(
                "meal_types has '{requested}', which is not a meal type. Use breakfast, lunch, dinner or snack, separated by commas."
            )
        })?;
        if !types.contains(&parsed) {
            types.push(parsed);
        }
    }
    if types.is_empty() {
        return Err(
            "meal_types has no values in it. Use breakfast, lunch, dinner or snack, or leave it blank for breakfast and lunch."
                .to_string(),
        );
    }
    Ok(types)
}

/// Replaces every control character in `text` with a space and collapses runs
/// of whitespace, so a stored name cannot start a line of its own in the prompt.
fn one_line(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lowercase_list(types: &[MealType]) -> String {
    types
        .iter()
        .map(|t| t.to_string().to_lowercase())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Render the planning prompt for a validated request.
pub(crate) fn render(request: &PlanRequest) -> String {
    let meal_types = lowercase_list(&request.meal_types);
    let days = request.day_count();
    let mut out = String::new();

    let _ = writeln!(
        out,
        "Help me plan meals toward each person's calorie and protein targets, \
         prepare a batch-cooking session, and put it all on the calendar, using the \
         fewd tools.\n"
    );
    if request.people.is_empty() {
        out.push_str(
            "People: not chosen yet. Ask me who to plan for before anything else, and \
             take the exact names from list_people.\n",
        );
    } else {
        let quoted: Vec<String> = request
            .people
            .iter()
            .map(|name| format!("{:?}", one_line(name)))
            .collect();
        let _ = writeln!(out, "People: {}", quoted.join(", "));
    }
    let _ = writeln!(
        out,
        "Dates: {} to {} ({days} day{}, inclusive)",
        request.start,
        request.end,
        if days == 1 { "" } else { "s" }
    );
    let _ = writeln!(out, "Meal types: {meal_types}");
    out.push_str(BODY);
    out
}

const BODY: &str = "
Follow these steps in order. Dates are YYYY-MM-DD. Do not write anything to fewd \
or the calendar until I approve the plan at the end of step 3, except a target \
I agree to save in step 1. After that, my approval of the plan covers the \
creates and the nutrition fills that follow from it; every later change and \
every delete needs its own go-ahead, as steps 5 and 8 say.

1. Read the family and the targets. Call `get_family_overview` for diets, \
dislikes and favorites, and `list_people` for each person's daily targets \
(`targets.calories` and `targets.protein_grams`). A person's `targets` is null \
when none is set. If a person has no calorie or protein target, ask me for it. \
If I give one, propose the target and ask me before `update_person` saves it \
(`calorie_target`, `protein_target_grams`); until I agree, plan against the \
figure I gave without saving it. Ask which meals of the day this plan leaves \
out, such as dinner, so the targets can be shared out across the whole day.

2. Read my schedule. If you have calendar tools, look at my calendar over the \
dates for busy days, travel, and meals eaten out. If you have a workout \
schedule, read it for training days that need more protein or calories. If you \
have neither, ask me which days are busy and which are workout days.

3. Choose the recipes. Search with `search_recipes`, filtering by the meal's \
tag and by diet tags from `list_diet_tags`, and use `excludes_for_persons` to \
skip dislikes. Each result carries `calories`, `protein_grams` and \
`keeps_days`. Pick recipes whose per-serving numbers add up to the targets. \
When I want to cook once and eat across several days, ask me for the prep day, \
then search again with `min_keeps_days` set to the number of days \
from the prep day to the last meal the recipe serves, so a recipe is never planned past the days it keeps. Check what is already booked with \
`list_meals` over the dates so nothing is doubled. For each chosen recipe whose \
`calories` or `protein_grams` is null, call `get_recipe` and read its \
`nutrition_per_serving`, which is a read and not a write. If it already has both \
calories and protein, leave that recipe alone. Otherwise keep every figure the \
recipe already states and work out the missing figures from its ingredients. \
Then show me the plan, day by day, with each person's estimated calories and protein, and \
list every recipe that will get estimated figures and which figures. Wait for \
my approval before step 4.

4. Fill in missing nutrition, and only what is missing. Work out the \
estimates before I approve, and save them only after. Once I approve, save the approved estimates: \
for each recipe you estimated, save the block with \
`update_recipe` in `nutrition_per_serving`. Send the stated figures unchanged, \
because the block replaces the old one whole. Set the block's `notes` to keep \
any existing note text and add \"Estimated from the ingredients: \" followed \
by exactly the figures you estimated, such as \"protein, fat\", because the \
note is how a reader of the recipe knows which figures are estimates. Tell me which recipes you estimated and which figures.

5. Schedule the meals. Call `create_meal` only for a slot with no meal in the \
`list_meals` result from step 3, once per date and meal type, with one \
serving per person: `kind` \"recipe\", `person_name`, `recipe_slug` and \
`servings_count`. The result has the meal's `id` and its `url`; keep both. \
For a slot that already has a meal, keep its `id` and `url`, and ask me before changing it. Then \
call `get_nutrition_summary` over the dates and compare each day's totals with \
the targets. The totals count only what is planned, so a day without dinner \
will read low. If the plan needs adjusting, tell me what you would change and \
ask me before you change a meal I already approved; then use `update_meal`, \
whose `servings` list replaces the meal's whole list, so send every serving with its existing `day_of_note`. \
Check `unreadable_meals`, and read the `reason` of each entry in a day's \
`uncounted` list: a recipe that states calories and protein but not carbs or \
fat is listed there too, and its calories and protein are still in the totals, \
so ignore carbs and fat unless a person has a target for them.

6. Offer a prep session. Use the prep day from step 3, or ask me which day to cook ahead; if I want one, \
call `list_prep_sessions` over that day first. If a session exists, ask me whether to \
add to it with `update_prep_session` or make another; to add, send every existing task again with the new \
ones, because `tasks` replaces the list. Otherwise call \
`create_prep_session` with that date, a title and ordered tasks. Interleave the \
tasks across recipes in the order to do them. Each task needs its `text`, and \
every task MUST carry `meal_ids`, the ids of every meal it covers, taken from \
the `id` in each `create_meal` result (or from `list_meals`), because a task \
with none counts toward no meal. Give each task its `recipe_slug`, \
`person_names` and `duration_minutes` too. Then, for each serving the session \
covers, call `update_meal` with a `day_of_note` on that serving, such as the \
day-of reheat step, resending the meal's whole servings list; my yes to the \
session covers these notes, but a serving that already has a `day_of_note` keeps it unless I agree to replace it, \
so resend every existing `day_of_note` with the servings. The session's result has its own `url`.

7. Put it on the calendar. If you have calendar tools, you will create one \
event per meal and one per prep session, with the item's fewd `url` in the \
event's description. Before creating or changing an event, search the calendar \
for that `url`: if an event already holds it, update that event and never add \
a second event for the same `url`. If a result carries a `url_note`, the \
server has no public address, so `url` is only a path that no event could be found by later: tell me so, \
create no calendar events, list each meal and session, and tell me to \
set `PUBLIC_BASE_URL` on the fewd server. For a meal several people share, when you put its \
event on one person's calendar, add `?person=<name>` (percent-encode the name) \
to the `url` so that person's serving shows first. If you have no calendar tools, list each meal \
and session with its `url` and tell me to add them myself.

8. Revising or removing a plan. To change a meal, call `list_meals` for its \
`id`, then `update_meal`; for a session, use `list_prep_sessions`, then \
`update_prep_session`. Tell me what will change. Ask me before you change \
anything I already approved. Whenever an update moves a meal's `date` or \
`meal_type`, or a session's `date`, update its calendar event to match, found \
by searching the calendar for the item's fewd `url`. To record that I did prep \
tasks, send their ids as `complete_task_ids` to `update_prep_session` (the ids \
are in the session's `tasks`, from `get_prep_session`); never resend `tasks` \
for that, because it replaces the list and gives every task a new id. If I \
skip a session, send `skipped` true; meal pages then show the full recipe. \
Adding a person or a recipe to a meal, swapping a recipe, or changing ad-hoc items detaches finished prep tasks that would otherwise cover the new food from that meal. \
After such a change, check the session with `get_prep_session` and re-plan the prep for that meal. \
`delete_meal` and `delete_prep_session` are permanent. Ask me before you \
delete, saying exactly what will go. A delete result carries no link, so first \
search the calendar for the item's fewd `url` and note which event it is, then \
delete the item, and only after the delete succeeds remove that event. \
If either step fails, tell me which step failed and what is left.

9. Say plainly what the totals leave out: every serving the nutrition summary \
listed in `uncounted` for a missing calorie or protein figure, every recipe \
whose numbers are your estimate, every day with meals left unplanned, and any \
`unreadable_meals`.

As you go, tell me if a fewd tool is missing that would have helped.";

#[cfg(test)]
mod tests {
    use super::*;

    fn args(start: &str, end: &str) -> PlanMealsWithPrepArgs {
        PlanMealsWithPrepArgs {
            start_date: start.into(),
            end_date: end.into(),
            people: None,
            meal_types: None,
        }
    }

    fn names() -> Vec<String> {
        vec!["Alice".into(), "Bob".into()]
    }

    #[test]
    fn defaults_to_the_signed_in_person_and_breakfast_and_lunch() {
        let req = resolve(&args("2026-06-08", "2026-06-10"), &names(), Some("Bob")).unwrap();
        assert_eq!(req.people, vec!["Bob"]);
        assert_eq!(req.meal_types, vec![MealType::Breakfast, MealType::Lunch]);
        assert_eq!(req.day_count(), 3);
    }

    #[test]
    fn people_match_case_insensitively_and_collapse_duplicates() {
        let mut a = args("2026-06-08", "2026-06-08");
        a.people = Some(" bob , ALICE,bob".into());
        let req = resolve(&a, &names(), None).unwrap();
        assert_eq!(req.people, vec!["Bob", "Alice"]);
    }

    #[test]
    fn nobody_signed_in_asks_the_model_to_choose() {
        let req = resolve(&args("2026-06-08", "2026-06-08"), &names(), None).unwrap();
        assert!(req.people.is_empty());
        let text = render(&req);
        assert!(text.contains("People: not chosen yet. Ask me who to plan for"));
        assert!(text.contains("(1 day, inclusive)"));
    }

    #[test]
    fn a_people_list_with_no_names_is_rejected() {
        let mut a = args("2026-06-08", "2026-06-08");
        a.people = Some(" , ".into());
        assert!(resolve(&a, &names(), Some("Bob"))
            .unwrap_err()
            .contains("people has no names"));
    }

    #[test]
    fn meal_types_keep_first_seen_order_without_duplicates() {
        let mut a = args("2026-06-08", "2026-06-08");
        a.meal_types = Some("snack, Dinner, SNACK".into());
        let req = resolve(&a, &names(), Some("Bob")).unwrap();
        assert_eq!(req.meal_types, vec![MealType::Snack, MealType::Dinner]);
    }
}
