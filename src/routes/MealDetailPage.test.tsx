import { act, fireEvent, screen, within } from '@testing-library/react'
import { Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMeal, makePerson, makeRecipe } from '../test/factories'
import { installFetchMock, mockJson, resetFetchMock } from '../test/fetchMock'
import { renderWithProviders } from '../test/renderWithProviders'
import type { PersonServing } from '../types/meal'
import type { ServingPrep } from '../types/prep'
import type { Ingredient } from '../types/recipe'
import { MealDetailPage } from './MealDetailPage'

beforeEach(() => installFetchMock())
afterEach(() => resetFetchMock())

const steve = makePerson({ id: 'p-steve', name: 'Steve' })
const alice = makePerson({ id: 'p-alice', name: 'Alice' })

function recipeServing(
  personId: string,
  overrides: Partial<Extract<PersonServing, { food_type: 'recipe' }>> = {},
): PersonServing {
  return {
    food_type: 'recipe',
    person_id: personId,
    recipe_id: 'r1',
    servings_count: 4,
    notes: null,
    ...overrides,
  }
}

function prep(personId: string, overrides: Partial<ServingPrep> = {}): ServingPrep {
  return {
    person_id: personId,
    recipe_id: 'r1',
    state: 'none_planned',
    outstanding: [],
    ...overrides,
  }
}

interface Setup {
  servings?: PersonServing[]
  prep?: ServingPrep[] | 'fail' | 'hang'
  people?: 'hang'
  recipe?: ReturnType<typeof makeRecipe> | null | 'fail' | 'hang'
  path?: string
}

// Wraps the mocked fetch so requests whose URL contains a fragment never settle.
function hangRequests(...fragments: string[]) {
  const base = global.fetch
  global.fetch = ((input: Parameters<typeof fetch>[0], init?: RequestInit) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
    if (fragments.some((f) => url.endsWith(f))) return new Promise<Response>(() => {})
    return base(input, init)
  }) as typeof fetch
}

function renderMeal(setup: Setup = {}) {
  const servings = setup.servings ?? [recipeServing('p-steve')]
  mockJson('GET', '/api/meals/m1', makeMeal({ id: 'm1', servings }))
  mockJson('GET', '/api/people', [steve, alice])
  if (setup.prep === 'fail') {
    mockJson('GET', '/api/meals/m1/prep', { message: 'boom' }, { status: 500 })
  } else {
    mockJson('GET', '/api/meals/m1/prep', setup.prep ?? servings.map((s) => prep(s.person_id)))
  }
  // The page resolves a serving's recipe by row id from the recipe list.
  if (setup.recipe === 'fail') {
    mockJson('GET', '/api/recipes', { message: 'boom' }, { status: 500 })
  } else {
    const recipe = setup.recipe === undefined
      ? makeRecipe({ id: 'r1', slug: 'egg-bites' })
      : setup.recipe
    mockJson('GET', '/api/recipes', recipe === null || recipe === 'hang' ? [] : [recipe])
  }
  const hung = [
    ...(setup.prep === 'hang' ? ['/prep'] : []),
    ...(setup.people === 'hang' ? ['/people'] : []),
    ...(setup.recipe === 'hang' ? ['/recipes'] : []),
  ]
  if (hung.length > 0) hangRequests(...hung)
  return renderWithProviders(
    <Routes>
      <Route path='/meals/:id' element={<MealDetailPage />} />
    </Routes>,
    { initialPath: setup.path ?? '/meals/m1' },
  )
}

const preppedState = (personId: string) => prep(personId, { state: 'prepped' })
const notPreppedState = (personId: string, skipped = false) =>
  prep(personId, {
    state: 'not_prepped',
    outstanding: [{
      session_id: 's1',
      task_id: 't1',
      text: 'Bake the casserole',
      session_skipped: skipped,
    }],
  })

describe('MealDetailPage', () => {
  it('shows a loading state before the meal arrives', () => {
    renderMeal()
    expect(screen.getByText(/loading meal/i)).toBeInTheDocument()
  })

  it('shows an error state when the meal request fails', async () => {
    mockJson('GET', '/api/meals/m1', { message: 'boom' }, { status: 500 })
    mockJson('GET', '/api/people', [steve])
    mockJson('GET', '/api/meals/m1/prep', [])
    renderWithProviders(
      <Routes>
        <Route path='/meals/:id' element={<MealDetailPage />} />
      </Routes>,
      { initialPath: '/meals/m1' },
    )
    expect(await screen.findByText(/failed to load meal/i)).toBeInTheDocument()
  })

  it('shows a not-found state when the meal is null', async () => {
    mockJson('GET', '/api/meals/m1', null)
    mockJson('GET', '/api/people', [steve])
    mockJson('GET', '/api/meals/m1/prep', [])
    renderWithProviders(
      <Routes>
        <Route path='/meals/:id' element={<MealDetailPage />} />
      </Routes>,
      { initialPath: '/meals/m1' },
    )
    expect(await screen.findByText(/meal not found/i)).toBeInTheDocument()
  })

  it('shows the day-of note first when the serving is prepped', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { day_of_note: 'Reheat 2 min' })],
      prep: [preppedState('p-steve')],
    })
    const note = await screen.findByText('Reheat 2 min')
    const toggle = await screen.findByRole('button', { name: /show recipe/i })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByText('Tomato')).not.toBeInTheDocument()
    // The note precedes the collapse control in reading order.
    expect(
      note.compareDocumentPosition(toggle) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy()
    fireEvent.click(toggle)
    expect(toggle).toHaveAttribute('aria-expanded', 'true')
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
  })

  it('shows the outstanding tasks and the recipe when prep is not done', async () => {
    renderMeal({ prep: [notPreppedState('p-steve')] })
    expect(await screen.findByText(/prep not done/i)).toBeInTheDocument()
    expect(screen.getByText('Bake the casserole')).toBeInTheDocument()
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
  })

  it("says the prep session was skipped when the outstanding task's session is skipped", async () => {
    renderMeal({ prep: [notPreppedState('p-steve', true)] })
    expect(await screen.findByText(/prep session was skipped/i)).toBeInTheDocument()
  })

  it('shows a prepped serving with no day-of note as prepped with the recipe one tap away', async () => {
    renderMeal({ prep: [preppedState('p-steve')] })
    expect(await screen.findByText(/prep is done/i)).toBeInTheDocument()
    expect(screen.queryByText(/Boil water/)).not.toBeInTheDocument()
    expect(await screen.findByRole('button', { name: /show recipe/i })).toBeInTheDocument()
  })

  it('drops the prep banner when its person does not match the serving', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { day_of_note: 'Reheat 2 min' })],
      prep: [preppedState('p-alice')],
    })
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText('Reheat 2 min')).not.toBeInTheDocument()
    expect(screen.queryByText(/prepped ahead/i)).not.toBeInTheDocument()
  })

  it('shows the recipe before the prep request settles', async () => {
    renderMeal({ prep: 'hang' })
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.getByText(/checking prep/i)).toBeInTheDocument()
  })

  it('shows the recipe when the people request never settles', async () => {
    renderMeal({ people: 'hang' })
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText('Unknown person')).not.toBeInTheDocument()
  })

  it('keeps the day-of note when the recipe request fails', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { day_of_note: 'Reheat 2 min' })],
      prep: [preppedState('p-steve')],
      recipe: 'fail',
    })
    expect(await screen.findByText('Reheat 2 min')).toBeInTheDocument()
    expect(await screen.findByText(/failed to load the recipe/i)).toBeInTheDocument()
  })

  it('offers retry and a recipe link when the recipe request fails', async () => {
    renderMeal({ recipe: 'fail' })
    expect(await screen.findByRole('button', { name: /retry/i })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /all recipes/i })).toHaveAttribute('href', '/recipes')
  })

  it('shows the prep banner on an ad-hoc serving', async () => {
    const items: Ingredient[] = [{ name: 'Toast', amount: { type: 'single', value: 2 } }]
    renderMeal({
      servings: [{ food_type: 'adhoc', person_id: 'p-steve', adhoc_items: items, notes: null }],
      prep: [{ ...notPreppedState('p-steve'), recipe_id: null }],
    })
    expect(await screen.findByText('Bake the casserole')).toBeInTheDocument()
    expect(screen.getByText(/Toast/)).toBeInTheDocument()
  })

  it('shows the recipe with no banner when no prep is planned', async () => {
    renderMeal()
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText(/prep not done/i)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /show recipe|hide recipe/i })).not
      .toBeInTheDocument()
  })

  it('says prep could not be checked and offers retry when the prep request fails', async () => {
    renderMeal({ prep: 'fail' })
    expect(await screen.findByText(/couldn't check prep/i)).toBeInTheDocument()
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText(/prep not done/i)).not.toBeInTheDocument()

    mockJson('GET', '/api/meals/m1/prep', [preppedState('p-steve')])
    fireEvent.click(screen.getByRole('button', { name: /retry/i }))
    expect(await screen.findByText(/prep is done/i)).toBeInTheDocument()
    expect(screen.queryByText(/couldn't check prep/i)).not.toBeInTheDocument()
  })

  it('says prep could not be checked on an ad-hoc serving too', async () => {
    const items: Ingredient[] = [{ name: 'Toast', amount: { type: 'single', value: 2 } }]
    renderMeal({
      servings: [{ food_type: 'adhoc', person_id: 'p-steve', adhoc_items: items, notes: null }],
      prep: 'fail',
    })
    expect(await screen.findByText(/couldn't check prep/i)).toBeInTheDocument()
  })

  it('keeps the meal on screen when a later refresh fails', async () => {
    const { client } = renderMeal()
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    mockJson('GET', '/api/meals/m1', { message: 'boom' }, { status: 500 })
    await act(() => client.invalidateQueries({ queryKey: ['meals', 'm1'], exact: true }))
    expect(await screen.findByText(/couldn't refresh/i)).toBeInTheDocument()
    expect(screen.getByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText(/failed to load meal/i)).not.toBeInTheDocument()
  })

  it('keeps the recipe on screen when a later recipe-list refresh fails', async () => {
    const { client } = renderMeal()
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    mockJson('GET', '/api/recipes', { message: 'boom' }, { status: 500 })
    await act(() => client.invalidateQueries({ queryKey: ['recipes'], exact: true }))
    expect(await screen.findByText(/couldn't refresh/i)).toBeInTheDocument()
    expect(screen.getByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText(/failed to load the recipe/i)).not.toBeInTheDocument()
  })

  it('shows the recipe name when the recipe is collapsed', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { day_of_note: 'Reheat 2 min' })],
      prep: [preppedState('p-steve')],
      recipe: makeRecipe({ id: 'r1', slug: 'egg-bites', name: 'Egg bites' }),
    })
    expect(await screen.findByRole('heading', { level: 3, name: 'Egg bites' }))
      .toBeInTheDocument()
    expect(screen.queryByText(/Boil water/)).not.toBeInTheDocument()
  })

  it('shows the portion and macros when the recipe is collapsed', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1.5 })],
      prep: [preppedState('p-steve')],
      recipe: makeRecipe({
        id: 'r1',
        slug: 'egg-bites',
        nutrition_per_serving: JSON.stringify({ calories: 501, protein_grams: 30 }),
      }),
    })
    expect(await screen.findByText('1.5 servings · 752 cal · 45g protein')).toBeInTheDocument()
    expect(screen.queryByText(/Boil water/)).not.toBeInTheDocument()
  })

  it('shows only the portion when the recipe has no nutrition', async () => {
    renderMeal({ servings: [recipeServing('p-steve', { servings_count: 1 })] })
    expect(await screen.findByText('1 serving')).toBeInTheDocument()
  })

  it('omits a macro figure that is not a number', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 2 })],
      recipe: makeRecipe({
        id: 'r1',
        slug: 'egg-bites',
        nutrition_per_serving: JSON.stringify({ calories: 'lots', protein_grams: 20 }),
      }),
    })
    expect(await screen.findByText('2 servings · 40g protein')).toBeInTheDocument()
    expect(screen.queryByText(/NaN/)).not.toBeInTheDocument()
  })

  it('shows the recipe again when a hidden prepped serving stops being prepped', async () => {
    const { client } = renderMeal({
      servings: [recipeServing('p-steve', { day_of_note: 'Reheat 2 min' })],
      prep: [preppedState('p-steve')],
    })
    fireEvent.click(await screen.findByRole('button', { name: /show recipe/i }))
    fireEvent.click(await screen.findByRole('button', { name: /hide recipe/i }))
    expect(screen.queryByText(/Boil water/)).not.toBeInTheDocument()

    mockJson('GET', '/api/meals/m1/prep', [notPreppedState('p-steve')])
    await act(() => client.invalidateQueries({ queryKey: ['meals', 'm1', 'prep'] }))

    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /show recipe|hide recipe/i })).not
      .toBeInTheDocument()
  })

  it('says the cooking view shows the full recipe when the portion differs', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1 })],
      recipe: makeRecipe({ id: 'r1', slug: 'egg-bites', servings: 6 }),
    })
    expect(await screen.findByText('Cooking view shows the full recipe (6 servings).'))
      .toBeInTheDocument()
  })

  it('does not say the cooking view differs when the portion matches the recipe', async () => {
    renderMeal({ servings: [recipeServing('p-steve', { servings_count: 4 })] })
    await screen.findByRole('link', { name: /start cooking/i })
    expect(screen.queryByText(/cooking view shows the full recipe/i)).not.toBeInTheDocument()
  })

  it('drops the prep banner when its recipe does not match the serving', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { recipe_id: 'r1', day_of_note: 'Reheat 2 min' })],
      prep: [{ ...preppedState('p-steve'), recipe_id: 'r-old' }],
    })
    expect(await screen.findByText(/Boil water/)).toBeInTheDocument()
    expect(screen.queryByText('Reheat 2 min')).not.toBeInTheDocument()
    expect(screen.queryByText(/prepped ahead/i)).not.toBeInTheDocument()
  })

  it("shows a recipe-missing note when the serving's recipe is gone", async () => {
    renderMeal({ recipe: null })
    expect(await screen.findByText(/recipe is no longer available/i)).toBeInTheDocument()
  })

  it('links each recipe serving to cook mode', async () => {
    renderMeal()
    const link = await screen.findByRole('link', { name: /cook/i })
    expect(link).toHaveAttribute('href', '/recipes/egg-bites?mode=cook')
  })

  it('links the recipe by its slug', async () => {
    renderMeal({ recipe: makeRecipe({ id: 'r1', slug: 'egg-bites' }) })
    const link = await screen.findByRole('link', { name: /cook/i })
    expect(link.getAttribute('href')).toContain('/recipes/egg-bites')
    expect(link.getAttribute('href')).not.toContain('r1')
  })

  it('does not call the scale endpoint', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1 })],
      recipe: makeRecipe({ id: 'r1', slug: 'egg-bites', servings: 4 }),
    })
    fireEvent.click(await screen.findByRole('checkbox', { name: /scaled amounts/i }))
    expect(screen.getByText('1')).toBeInTheDocument()
    expect(vi.mocked(fetch).mock.calls.some(([u]) => String(u).includes('/scale'))).toBe(false)
  })

  it('lists the items of an ad-hoc serving without a recipe block', async () => {
    const items: Ingredient[] = [{ name: 'Toast', amount: { type: 'single', value: 2 } }]
    renderMeal({
      servings: [{
        food_type: 'adhoc',
        person_id: 'p-steve',
        adhoc_items: items,
        notes: null,
      }],
    })
    expect(await screen.findByText(/Toast/)).toBeInTheDocument()
    expect(screen.queryByText(/Boil water/)).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: /cook/i })).not.toBeInTheDocument()
  })

  it('shows "this meal needs 1 of 6 servings"', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1 })],
      recipe: makeRecipe({ servings: 6 }),
    })
    expect(await screen.findByText('This meal needs 1 of 6 servings')).toBeInTheDocument()
  })

  it('swaps the ingredient list to scaled amounts when the toggle is on', async () => {
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1 })],
      recipe: makeRecipe({ servings: 4 }),
    })
    expect(await screen.findByText('4')).toBeInTheDocument()
    expect(screen.getByText(/Boil water/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('checkbox', { name: /scaled amounts/i }))
    expect(screen.queryByText('4')).not.toBeInTheDocument()
    expect(screen.getByText('1')).toBeInTheDocument()
    expect(screen.getByText(/Boil water/)).toBeInTheDocument()
  })

  it('scales amounts for a serving count of 1.5', async () => {
    const ingredients: Ingredient[] = [
      { name: 'Tomato', amount: { type: 'single', value: 4 }, unit: 'cups' },
      { name: 'Basil', amount: { type: 'range', min: 2, max: 4 }, unit: 'leaves' },
      { name: 'Salt', amount: { type: 'single', value: 0 }, unit: '' },
    ]
    renderMeal({
      servings: [recipeServing('p-steve', { servings_count: 1.5 })],
      recipe: makeRecipe({ servings: 4, ingredients: JSON.stringify(ingredients) }),
    })
    fireEvent.click(await screen.findByRole('checkbox', { name: /scaled amounts/i }))
    expect(screen.getByText('1.5')).toBeInTheDocument()
    expect(screen.getByText('0.75-1.5')).toBeInTheDocument()
    expect(screen.getByText(/Salt/)).toBeInTheDocument()
  })

  it('does not offer the toggle when the serving count matches the recipe', async () => {
    renderMeal()
    await screen.findByText(/Boil water/)
    expect(screen.queryByRole('checkbox', { name: /scaled amounts/i })).not.toBeInTheDocument()
  })

  describe('person ordering', () => {
    const servings = [recipeServing('p-alice'), recipeServing('p-steve')]
    const headings = () => screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)

    it("puts the named person's serving first", async () => {
      renderMeal({ servings, path: '/meals/m1?person=%20steve%20' })
      await screen.findAllByText(/Boil water/)
      expect(headings()).toEqual(['Steve', 'Alice'])
    })

    it('keeps stored order when the named person has no serving', async () => {
      renderMeal({ servings, path: '/meals/m1?person=Zed' })
      await screen.findAllByText(/Boil water/)
      expect(headings()).toEqual(['Alice', 'Steve'])
    })

    it('renders a heading per serving with the person name', async () => {
      renderMeal({ servings })
      await screen.findAllByText(/Boil water/)
      const sections = screen.getAllByRole('region')
      expect(sections).toHaveLength(2)
      expect(within(sections[0]).getByRole('heading', { name: 'Alice' })).toBeInTheDocument()
    })
  })
})
