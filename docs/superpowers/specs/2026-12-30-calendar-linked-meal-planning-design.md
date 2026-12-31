# Calendar-linked meal planning with prep sessions

Status: awaiting approval, 2026-12-30.

## Intent

Steve wants Claude Desktop to plan his breakfasts and lunches (and optionally dinners, and
optionally for Amanda) for a set of days, against calorie and macro targets, and to put the result
on his calendar the way Bevel puts workouts there. Each calendar event links to a fewd page that
says what to do at that moment: a prep block on Sunday links to the prep instructions, and "Monday
Breakfast" links to what to do on Monday morning.

The web planner is too clunky for either adult to use for this. The calendar becomes the daily
surface, Claude Desktop becomes the planning surface, and the web app becomes the place the links
land. Because the pages are ordinary web pages, Amanda can use them without Claude or a calendar.

## Goals

1. Claude Desktop can create, revise and remove a multi-day plan for one or more people over MCP.
2. Claude Desktop can check a plan against each person's daily calorie and macro targets.
3. Claude Desktop can author a prep session: an ordered, interleaved task list that covers several
   upcoming meals.
4. Every meal and every prep session has a stable URL that opens a useful page on a phone.
5. A meal page is always enough to make the meal, whether or not the prep happened.
6. An MCP prompt walks Claude through the whole flow, including writing the calendar events.

## Non-goals

- fewd does not read or write any calendar. Claude Desktop writes events with its own calendar
  connector.
- fewd does not store workout or health data. Claude Desktop reads those from their own sources and
  turns them into choices.
- Recipe export to Bevel or Lose It, a log of what was eaten, and the wider web cleanup are separate
  projects.
- The existing planner, templates and shopping pages keep working as they are. This project adds
  links from the planner and does not redesign it.

## Anti-goals

- A meal page that only makes sense when Sunday prep was completed. A skipped or half-finished prep
  session must degrade to cooking each meal from its recipe, with no replanning step required.
- A prep page whose check-off state lives on one device. Monday's meal page has to know what Sunday
  finished.

## Constraints

- Every schema change is a new migration file.
- MCP tools follow the existing conventions: descriptions lead with when to call the tool, unknown
  references fail with a message that names the discovery tool, and rich types are not flattened.
- The data-migration posture allows strict types and a one-time backfill.
- The production server is reached as `http://<host>:3000` on the home network. Links therefore work
  at home, where the cooking happens.

## Approaches considered

**A. Claude authors the prep session and fewd stores it (chosen).** Recipes carry a few make-ahead
facts. Claude reads those and the planned meals, writes an ordered task list, and saves it. fewd
renders it and tracks completion. Interleaving tasks across recipes is the valuable part of a prep
plan, and a model does that well. The cost is a new entity and two pages.

**B. fewd derives the prep plan.** Each recipe's steps are split into ahead and day-of, and fewd
assembles the prep page mechanically. This works with no model, but every recipe needs
restructuring and tasks cannot be interleaved across recipes.

**C. No new data.** Claude writes prep steps into the calendar event description and links to
recipe pages. This is a day of work, but nothing lands in fewd, there is no check-off, and Amanda
gets nothing.

Steve picked A, with the added requirement in goal 5. He also chose to keep one meal per slot over
one meal per person, and the native recipe with a scaled-ingredient toggle over a scaled cook mode.

## Design

### Data

**Recipes** gain make-ahead facts, all optional:

- `keeps_days`: whole days the cooked dish keeps refrigerated.
- `freezer_friendly`: whether it freezes well.
- `make_ahead_notes`: free text, such as how to store and reheat it.

**People** gain optional baseline daily targets: `calorie_target`, `protein_target_grams`,
`carbs_target_grams`, `fat_target_grams`. A baseline is one number per person. Day-specific
adjustments for workouts are Claude's reasoning in the conversation and are not stored.

**Meals** stay one per slot (date, meal type), each holding a serving per person, and each serving
may be a different recipe. Each recipe serving gains an optional `day_of_note`: the short
instruction that applies when prep was done, such as "reheat two squares for 90 seconds and add
fruit". The note lives in the serving JSON beside the existing `notes`.

**Prep sessions** are a new entity with a date, a title and optional notes. A session owns ordered
**prep tasks**, stored as rows in their own table so each can be checked off. A task has:

- markdown text,
- an optional estimated duration in minutes,
- an optional recipe it belongs to,
- the meals it serves, as a list of meal ids,
- an optional list of people it is for, empty meaning everyone at those meals,
- a nullable completion time.

A session also has a nullable `skipped_at`, set when the user says the session is not happening.

### How the fallback works

Prep state is derived per serving, never stored. A task applies to a serving when it serves the
serving's meal, its recipe is unset or matches the serving's recipe, and its people list is empty or
includes the serving's person.

- **Prepped**: at least one task applies, and every applicable task is complete.
- **Not prepped**: an applicable task is incomplete. A completed task counts even when its
  session is skipped; skipping only changes how the page words the outstanding tasks.
- **No prep planned**: no task applies.

The meal page shows one section per serving and reads that state for each:

- Prepped: the `day_of_note` leads, and the recipe is available below, collapsed.
- Not prepped: a banner says the prep is outstanding and lists the unfinished tasks, and the recipe
  is shown.
- No prep planned: the recipe is shown.

The recipe is shown at its native yield, with a line such as "this meal needs 1 of 6 servings" and
a link into the recipe's existing cook mode. A toggle swaps the ingredient list to the amounts for
this serving, using the existing scale preview. Instruction text is never rescaled. A scaled cook
mode is not part of this project.

Nothing has to be replanned for the fallback to work. Claude can still be asked to replan, and it
sees the same state through `get_prep_session`.

Deleting a meal removes its id from any task that serves it. A task left serving no meal stays in
the session, because the user may still want to do it.

### MCP surface

New and changed tools:

- `update_meal` and `delete_meal`, so a plan can be revised. Both are thin wrappers, because
  `MealService::update` and `delete` and the `/meals/{id}` HTTP routes already exist.
- `create_prep_session`, `get_prep_session`, `update_prep_session` and `delete_prep_session`.
  Updating the task list replaces it whole; completion times survive for tasks whose text is
  unchanged. `update_prep_session` can also mark tasks complete or the session skipped, so the user
  can say "I did everything but the chicken".
- `list_prep_sessions` for a date range.
- `get_nutrition_summary` for a date range and optional people. It returns, per person per day,
  total calories and macros beside the person's targets, and names every serving it could not
  count: a recipe with no nutrition, or ad-hoc items.
- `update_person` accepts the four targets, and `get_family_overview` shows them.
- `create_recipe` and `update_recipe` accept the make-ahead facts, `get_recipe` returns them, and
  `search_recipes` can filter on `keeps_days` of at least N.
- `search_recipes` and `list_curated_recipes` results include calories and protein per serving, so
  Claude can choose against targets without reading every recipe.
- Every tool that returns a meal, a prep session or a recipe includes its absolute `url`.

Absolute URLs need a base. A new `PUBLIC_BASE_URL` environment variable supplies it. When it is
unset, tools return a path and say that the base URL is not configured.

### MCP prompt

A new prompt, `plan_meals_with_prep`, sits beside `weekly_dinner_plan`. It takes the people, the
date range, and which meal types to plan. It tells Claude to:

1. Read the family overview and targets, and ask for any target that is missing.
2. Look at the user's calendar and workout schedule if it has tools for them, and ask if it does
   not.
3. Choose recipes that fit the targets, preferring ones whose `keeps_days` covers the span when the
   user wants to batch.
4. For a chosen recipe with no nutrition, estimate it from the ingredients and save it with
   `update_recipe`, marked as an estimate in the nutrition note.
5. Create the meals, then check `get_nutrition_summary` and adjust.
6. Offer a prep session, write it with interleaved tasks, and set each covered serving's
   `day_of_note`.
7. Create calendar events: one per meal and one per prep session, each with the fewd URL. If no
   calendar tool is available, list the links for the user to add.
8. When revising or removing a plan, find the calendar events to change by searching the calendar
   for the meal's or session's fewd URL.
9. Say plainly which servings the totals exclude.

### Web

- `/meals/:id`: the meal page described under the fallback, showing each person's portion and
  macros. A `?person=<name>` parameter puts that person's serving first, and calendar links use it.
- `/prep/:id`: the prep session page. Tasks are shown in order with check-off, the current task is
  visually anchored in the manner of cook mode, and each task links to its recipe. A "skip this
  session" action sets `skipped_at`, and it can be undone.
- The planner links each meal to its meal page and shows prep sessions on their dates.
- Completion state is stored on the server, through new HTTP routes for prep sessions and task
  completion. `GET /meals/{id}` exists and answers `200 null` for an unknown id; the meal page shows
  a not-found state for that.
- The recipe edit form and recipe page expose the make-ahead facts. The family page exposes the
  targets.

## Delivery

The work ships as a stack of pull requests, each useful alone:

1. `update_meal` and `delete_meal`.
2. Person targets, nutrition in search results, and `get_nutrition_summary`.
3. Recipe make-ahead facts, across migration, HTTP, MCP and the web form.
4. Prep sessions and `day_of_note`: migration, services, HTTP routes and MCP tools.
5. The meal page, the prep page, the planner links, `PUBLIC_BASE_URL`, and URLs in tool results.
   URLs wait for this step so that no calendar link points at a page that does not exist.
6. The `plan_meals_with_prep` prompt and its documentation.

Steve can plan breakfasts and lunches in Claude Desktop after the first two.

## Left to the builder

- Column types and whether make-ahead facts are three columns or one JSON column.
- Exact tool input and output shapes, within the existing schema conventions.
- Page layout and styling, following the cook-mode principles of visual anchoring, low cognitive
  load and resilience to interruption.
- Whether `get_nutrition_summary` shares code with the shopping aggregator's walk over meal
  servings.

## Calls made without asking

- Targets are a stored baseline only; per-day targets are not stored.
- Links are home-network links. Reaching fewd away from home is not part of this project.
- `weekly_dinner_plan` stays as it is.
- fewd stores no reference to calendar events. Claude finds them by their fewd URL.
- Ad-hoc servings stay uncounted in the nutrition summary. A breakfast or lunch that needs counting
  is saved as a recipe.
