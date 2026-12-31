import { useId, useState } from 'react'
import { Link } from 'react-router-dom'
import type { PersonServing } from '../types/meal'
import type { ServingPrep } from '../types/prep'
import { formatAmount, type ParsedRecipe, scaleIngredient } from '../types/recipe'
import { IngredientLineText } from './IngredientLineText'
import { RecipeMarkdown } from './RecipeMarkdown'

export interface MealServingSectionProps {
  serving: PersonServing
  personName: string
  /** The serving's recipe, or null when it no longer exists. Ignored for an ad-hoc serving. */
  recipe: ParsedRecipe | null
  /** The serving's prep state; undefined when it is unknown, which shows no prep banner. */
  prep: ServingPrep | undefined
  /** True while the prep request is in flight. */
  prepPending?: boolean
  /** Set when the prep request failed; the section says so and offers `retry`. */
  prepError?: { retry: () => void }
  /** Set while the recipe request is in flight or after it failed; `recipe` is null then. */
  recipeLoad?: { status: 'loading' } | { status: 'error'; retry: () => void }
}

/** One person's part of a meal: what to do about prep, then what to cook. */
export function MealServingSection(
  { serving, personName, recipe, prep, prepPending, prepError, recipeLoad }:
    MealServingSectionProps,
) {
  const headingId = useId()
  return (
    <section aria-labelledby={headingId} className='card p-4 space-y-3'>
      <h2 id={headingId} className='font-heading text-xl text-stone-800'>{personName}</h2>
      {serving.notes && <p className='text-sm text-stone-600 italic'>{serving.notes}</p>}
      {prepPending && <p className='text-sm text-stone-500'>Checking prep…</p>}
      {prepError && (
        <div className='panel-warning flex flex-wrap items-center gap-2 text-sm'>
          <p className='font-semibold text-stone-800'>Couldn't check prep</p>
          <button type='button' className='btn-sm btn-outline' onClick={prepError.retry}>
            Retry
          </button>
        </div>
      )}
      {serving.food_type === 'adhoc'
        ? (
          <>
            <PrepBanner prep={prep} dayOfNote={undefined} />
            <ul className='space-y-1'>
              {serving.adhoc_items.map((item, i) => (
                <li key={i} className='text-sm'>
                  <IngredientLineText ingredient={item} />
                </li>
              ))}
            </ul>
          </>
        )
        : (
          <RecipeServing
            servingsCount={serving.servings_count}
            dayOfNote={serving.day_of_note}
            recipe={recipe}
            prep={prep}
            recipeLoad={recipeLoad}
          />
        )}
    </section>
  )
}

function PrepBanner(
  { prep, dayOfNote }: { prep: ServingPrep | undefined; dayOfNote: string | undefined },
) {
  if (prep?.state === 'prepped') {
    return (
      <div className='panel-primary'>
        <p className='text-xs font-semibold uppercase tracking-wide text-primary-700'>
          Prepped ahead
        </p>
        <p className='text-base font-medium text-stone-800'>
          {dayOfNote || 'The prep is done.'}
        </p>
      </div>
    )
  }
  if (prep?.state === 'not_prepped') {
    return (
      <div className='panel-warning'>
        <p className='font-semibold text-stone-800'>Prep not done</p>
        <ul className='mt-1 space-y-1 text-sm'>
          {prep.outstanding.map((task) => (
            <li key={task.task_id}>
              {task.text}
              {task.session_skipped && (
                <span className='text-stone-500 italic'>{' (the prep session was skipped)'}</span>
              )}
            </li>
          ))}
        </ul>
        <p className='mt-1 text-sm text-stone-600'>Cook it from scratch with the recipe below.</p>
      </div>
    )
  }
  return null
}

// This builds a line such as "1.5 servings · 752 cal · 45g protein". It adds the
// calories and protein for that many servings only when the recipe lists them as
// numbers, and it rounds each total to a whole number.
function portionLine(servingsCount: number, recipe: ParsedRecipe | null): string {
  const count = formatAmount({ type: 'single', value: servingsCount })
  const parts = [`${count} ${servingsCount === 1 ? 'serving' : 'servings'}`]
  const calories = recipe?.nutrition_per_serving?.calories
  const protein = recipe?.nutrition_per_serving?.protein_grams
  if (typeof calories === 'number' && Number.isFinite(calories)) {
    parts.push(`${Math.round(calories * servingsCount)} cal`)
  }
  if (typeof protein === 'number' && Number.isFinite(protein)) {
    parts.push(`${Math.round(protein * servingsCount)}g protein`)
  }
  return parts.join(' · ')
}

function RecipeServing({ servingsCount, dayOfNote, recipe, prep, recipeLoad }: {
  servingsCount: number
  dayOfNote: string | undefined
  recipe: ParsedRecipe | null
  prep: ServingPrep | undefined
  recipeLoad: MealServingSectionProps['recipeLoad']
}) {
  const bodyId = useId()
  const prepped = prep?.state === 'prepped'
  // A prepped serving keeps its recipe folded away until the person opens it. The
  // recipe is always shown while prep is not confirmed complete, whatever the
  // person chose earlier.
  const [chosenExpanded, setChosenExpanded] = useState<boolean | null>(null)
  const expanded = prepped ? chosenExpanded ?? false : true

  return (
    <>
      <PrepBanner prep={prep} dayOfNote={dayOfNote} />
      {recipe && <h3 className='font-heading text-lg text-stone-800'>{recipe.name}</h3>}
      <p className='text-sm text-stone-600'>{portionLine(servingsCount, recipe)}</p>
      {recipeLoad?.status === 'loading'
        ? <p className='text-sm text-stone-500 animate-pulse'>Loading recipe...</p>
        : recipeLoad?.status === 'error'
        ? (
          <div className='flex flex-wrap items-center gap-2 text-sm'>
            <p className='text-red-600'>Failed to load the recipe.</p>
            <button type='button' className='btn-sm btn-outline' onClick={recipeLoad.retry}>
              Retry
            </button>
            <Link to='/recipes' className='btn-sm btn-outline'>All recipes</Link>
          </div>
        )
        : recipe === null
        ? <p className='text-sm text-stone-500'>This recipe is no longer available.</p>
        : (
          <>
            <div className='flex flex-wrap items-center gap-2'>
              {prepped && (
                <button
                  type='button'
                  className='btn-sm btn-outline'
                  aria-expanded={expanded}
                  aria-controls={bodyId}
                  onClick={() => setChosenExpanded(!expanded)}
                >
                  {expanded ? 'Hide recipe' : 'Show recipe'}
                </button>
              )}
              <Link to={`/recipes/${recipe.slug}?mode=cook`} className='btn-sm btn-primary'>
                Start cooking
              </Link>
              {recipe.servings > 0 && servingsCount !== recipe.servings && (
                <p className='text-xs text-stone-500'>
                  {`Cooking view shows the full recipe (${recipe.servings} servings).`}
                </p>
              )}
            </div>
            <div id={bodyId}>
              {expanded && <RecipeBody recipe={recipe} servingsCount={servingsCount} />}
            </div>
          </>
        )}
    </>
  )
}

function RecipeBody({ recipe, servingsCount }: { recipe: ParsedRecipe; servingsCount: number }) {
  const [scaled, setScaled] = useState(false)
  const differs = servingsCount !== recipe.servings && recipe.servings > 0
  const ingredients = scaled && differs
    ? recipe.ingredients.map((ing) => scaleIngredient(ing, servingsCount / recipe.servings))
    : recipe.ingredients

  return (
    <div className='space-y-3'>
      {differs && (
        <div className='space-y-1'>
          <p className='text-sm font-medium text-stone-700'>
            {`This meal needs ${servingsCount} of ${recipe.servings} servings`}
          </p>
          <label className='flex items-center gap-2 text-sm min-h-11'>
            <input
              type='checkbox'
              checked={scaled}
              onChange={(e) => setScaled(e.target.checked)}
            />
            Scaled amounts
          </label>
        </div>
      )}
      <div>
        <h3 className='font-semibold mb-1'>Ingredients</h3>
        {ingredients.length > 0
          ? (
            <ul className='space-y-1'>
              {ingredients.map((ing, i) => (
                <li key={i} className='text-sm'>
                  <IngredientLineText ingredient={ing} />
                </li>
              ))}
            </ul>
          )
          : <p className='text-sm text-stone-400'>No ingredients listed</p>}
      </div>
      <div>
        <h3 className='font-semibold mb-1'>Instructions</h3>
        {recipe.instructions
          ? <RecipeMarkdown markdown={recipe.instructions} variant='detail' />
          : <p className='text-sm text-stone-400'>No instructions</p>}
      </div>
    </div>
  )
}
