import { useParams, useSearchParams } from 'react-router-dom'
import { EmptyState } from '../components/EmptyState'
import { MealServingSection } from '../components/MealServingSection'
import { useMeal } from '../hooks/useMeals'
import { usePeople } from '../hooks/usePeople'
import { useMealPrep } from '../hooks/usePrep'
import { useRecipes } from '../hooks/useRecipes'
import { parseMeal, type PersonServing } from '../types/meal'
import type { ServingPrep } from '../types/prep'
import { parseRecipe } from '../types/recipe'

function normalizeName(name: string): string {
  return name.trim().toLowerCase()
}

function formatDate(date: string): string {
  const [y, m, d] = date.split('-').map(Number)
  if (!y || !m || !d) return date
  return new Date(y, m - 1, d).toLocaleDateString(undefined, {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  })
}

// A serving stores its recipe's row id, while the recipe route is addressed by slug,
// so the recipe comes from the list and is matched on `id`.
function RecipeServingSection({ serving, personName, prep, prepPending, prepError }: {
  serving: Extract<PersonServing, { food_type: 'recipe' }>
  personName: string
  prep: ServingPrep | undefined
  prepPending: boolean
  prepError: { retry: () => void } | undefined
}) {
  const { data: recipes, isPending, error, refetch } = useRecipes()
  const recipe = recipes?.find((r) => r.id === serving.recipe_id)
  return (
    <MealServingSection
      serving={serving}
      personName={personName}
      recipe={recipe ? parseRecipe(recipe) : null}
      prep={prep}
      prepPending={prepPending}
      prepError={prepError}
      recipeLoad={isPending
        ? { status: 'loading' }
        : error && !recipes
        ? { status: 'error', retry: () => void refetch() }
        : undefined}
    />
  )
}

// A recipe list that loaded once keeps serving its data when a later refetch fails.
function RecipeRefreshNotice() {
  const { isRefetchError } = useRecipes()
  if (!isRefetchError) return null
  return <p className='text-sm text-stone-500'>Couldn't refresh recipes. Showing the last copy.</p>
}

export function MealDetailPage() {
  const { id } = useParams<{ id: string }>()
  const [searchParams] = useSearchParams()
  const { data: meal, isPending, error, isRefetchError } = useMeal(id ?? '')
  const people = usePeople()
  const mealPrep = useMealPrep(id ?? '')

  // People and prep only enrich the page, so only the meal itself holds it back.
  if (isPending) {
    return <div className='p-6 text-stone-500 animate-pulse'>Loading meal...</div>
  }

  if (error && meal === undefined) {
    return (
      <div className='p-6'>
        <EmptyState emoji='⚠️' title='Failed to load meal' description={error.message} />
      </div>
    )
  }

  if (!meal) {
    return (
      <div className='p-6'>
        <EmptyState
          emoji='🔍'
          title='Meal not found'
          description="We couldn't find this meal. It may have been deleted."
        />
      </div>
    )
  }

  const parsed = parseMeal(meal)
  const nameById = new Map((people.data ?? []).map((p) => [p.id, p.name]))
  const peopleSettled = !people.isPending
  const nameOf = (serving: PersonServing) =>
    nameById.get(serving.person_id) ?? (peopleSettled ? 'Unknown person' : 'Person')
  // Prep states come back in the meal's stored serving order. An entry applies
  // only when its person and recipe match the serving, because the meal and its
  // prep are separate requests and either may be newer than the other. After a
  // failed prep request no entry applies, so no serving claims to be prepped.
  const prepError = mealPrep.isError ? { retry: () => void mealPrep.refetch() } : undefined
  const entries = parsed.servings.map((serving, index) => {
    const candidate = mealPrep.data?.[index]
    const recipeId = serving.food_type === 'recipe' ? serving.recipe_id : null
    const matches = !prepError && candidate?.person_id === serving.person_id
      && (candidate.recipe_id ?? null) === recipeId
    return { serving, index, prep: matches ? candidate : undefined }
  })

  // Once people has loaded, the named person's sections come first; every other
  // section keeps its order.
  const wanted = peopleSettled ? normalizeName(searchParams.get('person') ?? '') : ''
  const named = (e: (typeof entries)[number]) =>
    wanted !== '' && normalizeName(nameOf(e.serving)) === wanted
  const ordered = [...entries.filter(named), ...entries.filter((e) => !named(e))]

  return (
    <div className='p-4 sm:p-6 max-w-2xl mx-auto space-y-4'>
      <header>
        <h1 className='font-heading text-2xl text-stone-800'>{parsed.meal_type}</h1>
        <p className='text-sm text-stone-500'>{formatDate(parsed.date)}</p>
      </header>
      {isRefetchError && (
        <p className='text-sm text-stone-500'>Couldn't refresh this meal. Showing the last copy.</p>
      )}
      {parsed.servings.some((s) => s.food_type === 'recipe') && <RecipeRefreshNotice />}
      {ordered.length === 0 && <p className='text-stone-500'>Nothing is planned for this meal.</p>}
      {ordered.map(({ serving, index, prep }) =>
        serving.food_type === 'recipe'
          ? (
            <RecipeServingSection
              key={index}
              serving={serving}
              personName={nameOf(serving)}
              prep={prep}
              prepPending={mealPrep.isPending}
              prepError={prepError}
            />
          )
          : (
            <MealServingSection
              key={index}
              serving={serving}
              personName={nameOf(serving)}
              recipe={null}
              prep={prep}
              prepPending={mealPrep.isPending}
              prepError={prepError}
            />
          )
      )}
    </div>
  )
}
