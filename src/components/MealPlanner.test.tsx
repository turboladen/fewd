import { fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  makeMeal,
  makeMealTemplate,
  makePerson,
  makePrepSession,
  makeRecipe,
} from '../test/factories'
import { installFetchMock, mockJson, resetFetchMock } from '../test/fetchMock'
import { renderWithProviders } from '../test/renderWithProviders'
import type { PersonServing } from '../types/meal'
import { MealPlanner } from './MealPlanner'

// Pin "today" to a Monday so MealPlanner's week range is deterministic.
// Monday 2026-04-20 through Sunday 2026-04-26.
const MONDAY = '2026-04-20'
const SUNDAY = '2026-04-26'
const MEALS_URL = `/api/meals?start_date=${MONDAY}&end_date=${SUNDAY}`

beforeEach(() => {
  // toFake: ['Date'] — fake Date only, leave setTimeout/Promise etc. alone
  // so React Query's async flows still resolve naturally.
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-04-20T12:00:00'))
  installFetchMock()
})
afterEach(() => {
  resetFetchMock()
  vi.useRealTimers()
})

describe('MealPlanner — plan a meal on a day slot', () => {
  it('creates a meal from an empty slot, closes the editor, and renders it back in the grid', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [])

    const { client } = renderWithProviders(<MealPlanner />)
    const invalidateSpy = vi.spyOn(client, 'invalidateQueries')

    // Wait for the planner to render; 7 "Dinner" slot buttons (one per day).
    // Click Monday's (index 0).
    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    const mondayDinner = screen.getAllByRole('button', { name: /Dinner/ })[0]
    expect(mondayDinner).toHaveTextContent('+ Plan')
    fireEvent.click(mondayDinner)

    // Editor opens with Alice + an "Add Recipe" button for her.
    await screen.findByRole('button', { name: 'Create Meal' })
    // PersonServingEditor renders an "+ Recipe" button per person; click Alice's.
    fireEvent.click(screen.getByRole('button', { name: /Recipe/ }))

    // Pick Pasta in the recipe combobox (only combobox on the screen).
    const recipePicker = await screen.findByRole('combobox')
    fireEvent.focus(recipePicker)
    fireEvent.click(await screen.findByRole('option', { name: 'Pasta' }))

    // Stage the POST response and the post-invalidation GET refetch.
    const pastaServing: PersonServing = {
      food_type: 'recipe',
      person_id: 'p1',
      recipe_id: 'r-pasta',
      servings_count: 1,
      notes: null,
    }
    const createdMeal = makeMeal({
      id: 'm-new',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [pastaServing],
    })
    mockJson('POST', '/api/meals', createdMeal)
    mockJson('GET', MEALS_URL, [createdMeal]) // shadow: post-mutation refetch

    fireEvent.click(screen.getByRole('button', { name: 'Create Meal' }))

    // After save: editor closes and the slot now shows Alice + Pasta.
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Create Meal' })).not.toBeInTheDocument()
    })
    // The Monday Dinner slot rendering the meal now includes Alice and Pasta.
    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))
    expect(screen.getAllByText(/Alice/).length).toBeGreaterThan(0)

    // Invalidation contract: useCreateMeal invalidates both 'meals' and 'recipes'.
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: ['meals'] })
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: ['recipes'] })
  })
})

describe('MealPlanner — applying a template', () => {
  it('merges a template\'s servings into the editor when "Use Template" is clicked', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pizza = makeRecipe({ id: 'r-pizza', name: 'Pizza', servings: 4 })
    const pizzaServing: PersonServing = {
      food_type: 'recipe',
      person_id: 'p1',
      recipe_id: 'r-pizza',
      servings_count: 2,
      notes: null,
    }
    const template = makeMealTemplate({
      id: 't-pizza',
      name: 'Pizza Friday',
      meal_type: 'Dinner',
      servings: [pizzaServing],
    })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pizza])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [template])

    renderWithProviders(<MealPlanner />)

    // Open the Monday Dinner editor (first of 7 Dinner slots).
    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Create Meal' })

    // Click "Use Template" — picker expands with the template row.
    fireEvent.click(screen.getByRole('button', { name: 'Use Template' }))
    const templateRow = await screen.findByRole('button', { name: /Pizza Friday/ })

    fireEvent.click(templateRow)

    // The editor now has a serving for Alice with Pizza selected.
    // The recipe picker displays the selected recipe's name.
    await waitFor(() => {
      const pickers = screen.getAllByRole('combobox') as HTMLInputElement[]
      const pizzaSelected = pickers.some((p) => p.value === 'Pizza')
      expect(pizzaSelected).toBe(true)
    })
  })
})

describe('MealPlanner — ServingMismatchBanner wiring', () => {
  it('shows the serving-mismatch banner inside the editor when totals < recipe servings', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const bob = makePerson({ id: 'p2', name: 'Bob' })
    // Recipe makes 4 servings.
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    // Existing meal: Alice + Bob each take 1 serving (total planned = 2, recipe makes 4 → mismatch).
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [
        {
          food_type: 'recipe',
          person_id: 'p1',
          recipe_id: 'r-pasta',
          servings_count: 1,
          notes: null,
        },
        {
          food_type: 'recipe',
          person_id: 'p2',
          recipe_id: 'r-pasta',
          servings_count: 1,
          notes: null,
        },
      ],
    })
    mockJson('GET', '/api/people', [alice, bob])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    // Wait for the meal to render in the grid (shows Pasta text in the slot).
    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))

    // Open the Monday Dinner editor (click the slot containing the existing meal).
    const dinnerSlots = screen.getAllByRole('button', { name: /Dinner/ })
    fireEvent.click(dinnerSlots[0])

    // ServingMismatchBanner copy: "Pasta makes 4 servings, but you've planned 2."
    await waitFor(() => {
      expect(screen.getByText(/makes 4/)).toBeInTheDocument()
    })
    expect(screen.getByRole('button', { name: /Adjust to Full Recipe/ })).toBeInTheDocument()
  })
})

describe('MealPlanner — default recipe for a new serving', () => {
  // servings_count: 4 matches the recipes' full yield so no ServingMismatchBanner
  // renders — its "Adjust to Full Recipe" button would match /Recipe/ queries below.
  function makeRecipeServing(personId: string, recipeId: string): PersonServing {
    return {
      food_type: 'recipe',
      person_id: personId,
      recipe_id: recipeId,
      servings_count: 4,
      notes: null,
    }
  }

  it('defaults a new serving to the recipe another person already picked in the slot', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const bob = makePerson({ id: 'p2', name: 'Bob' })
    // 'Bacon Fried Rice' sorts first alphabetically — the old buggy default.
    const baconFriedRice = makeRecipe({ id: 'r-bacon', name: 'Bacon Fried Rice', servings: 4 })
    const tacos = makeRecipe({ id: 'r-tacos', name: 'Tacos', servings: 4 })
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [makeRecipeServing('p1', 'r-tacos')],
    })
    mockJson('GET', '/api/people', [alice, bob])
    mockJson('GET', '/api/recipes', [baconFriedRice, tacos])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    // Open the Monday Dinner editor.
    await waitFor(() => expect(screen.getAllByText(/Tacos/).length).toBeGreaterThan(0))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Save Changes' })

    // Click Bob's "+ Recipe" button (one per person; Bob is second).
    const addRecipeButtons = screen.getAllByRole('button', { name: /Recipe/ })
    fireEvent.click(addRecipeButtons[1])

    // Bob's new serving defaults to Tacos — the recipe Alice already picked.
    // The picker displays the selected recipe's name.
    await waitFor(() => {
      const pickers = screen.getAllByRole('combobox') as HTMLInputElement[]
      expect(pickers).toHaveLength(2)
      expect(pickers[1].value).toBe('Tacos')
    })
  })

  it('defaults to the most-recently-added recipe when the slot has several', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const bob = makePerson({ id: 'p2', name: 'Bob' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    const tacos = makeRecipe({ id: 'r-tacos', name: 'Tacos', servings: 4 })
    // Alice picked Pasta first, then Tacos — Tacos is the latest pick.
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [makeRecipeServing('p1', 'r-pasta'), makeRecipeServing('p1', 'r-tacos')],
    })
    mockJson('GET', '/api/people', [alice, bob])
    mockJson('GET', '/api/recipes', [pasta, tacos])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Save Changes' })

    const addRecipeButtons = screen.getAllByRole('button', { name: /Recipe/ })
    fireEvent.click(addRecipeButtons[1])

    await waitFor(() => {
      const pickers = screen.getAllByRole('combobox') as HTMLInputElement[]
      expect(pickers).toHaveLength(3)
      expect(pickers[2].value).toBe('Tacos')
    })
  })

  it('follows the latest explicit pick, not map order, when an earlier person re-picks', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const bob = makePerson({ id: 'p2', name: 'Bob' })
    const carol = makePerson({ id: 'p3', name: 'Carol' })
    // servings: 1 so a 1-serving pick is a full recipe — no ServingMismatchBanner
    // whose "Adjust to Full Recipe" button would match the /Recipe/ queries below.
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 1 })
    const tacos = makeRecipe({ id: 'r-tacos', name: 'Tacos', servings: 1 })
    mockJson('GET', '/api/people', [alice, bob, carol])
    mockJson('GET', '/api/recipes', [pasta, tacos])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Create Meal' })

    // Alice picks Pasta via the combobox.
    fireEvent.click(screen.getAllByRole('button', { name: /Recipe/ })[0])
    const alicePicker = await screen.findByRole('combobox')
    fireEvent.focus(alicePicker)
    fireEvent.click(await screen.findByRole('option', { name: 'Pasta' }))

    // Bob's new serving defaults to Alice's pick.
    fireEvent.click(screen.getAllByRole('button', { name: /Recipe/ })[1])
    await waitFor(() => {
      const pickers = screen.getAllByRole('combobox') as HTMLInputElement[]
      expect(pickers).toHaveLength(2)
      expect(pickers[1].value).toBe('Pasta')
    })

    // Alice changes her mind to Tacos — now the latest explicit pick,
    // even though Bob's Pasta serving comes later in map order.
    fireEvent.focus(screen.getAllByRole('combobox')[0])
    fireEvent.click(await screen.findByRole('option', { name: 'Tacos' }))

    // Carol's new serving follows Alice's re-pick, not Bob's older Pasta.
    fireEvent.click(screen.getAllByRole('button', { name: /Recipe/ })[2])
    await waitFor(() => {
      const pickers = screen.getAllByRole('combobox') as HTMLInputElement[]
      expect(pickers).toHaveLength(3)
      expect(pickers[2].value).toBe('Tacos')
    })
  })

  it('defaults the first serving in an empty slot to unselected, not the first recipe', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const baconFriedRice = makeRecipe({ id: 'r-bacon', name: 'Bacon Fried Rice', servings: 4 })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [baconFriedRice])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Create Meal' })

    fireEvent.click(screen.getByRole('button', { name: /Recipe/ }))

    const recipePicker = await screen.findByRole('combobox') as HTMLInputElement
    expect(recipePicker.value).toBe('')
  })

  it('blocks saving a serving with no recipe selected', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [])
    // No POST /api/meals mock registered — a save attempt would throw.

    renderWithProviders(<MealPlanner />)

    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Create Meal' })

    // Add a recipe serving but leave it unselected.
    fireEvent.click(screen.getByRole('button', { name: /Recipe/ }))
    await screen.findByRole('combobox')

    fireEvent.click(screen.getByRole('button', { name: 'Create Meal' }))

    // Validation error appears and the editor stays open.
    await screen.findByText(/select a recipe/i)
    expect(screen.getByRole('button', { name: 'Create Meal' })).toBeInTheDocument()
  })
})

describe('MealPlanner — ad-hoc ingredient names', () => {
  it('blocks saving an ad-hoc row with data but no name and names the person', async () => {
    mockJson('GET', '/api/people', [
      makePerson({ id: 'p1', name: 'Alice' }),
      makePerson({ id: 'p2', name: 'Bob' }),
    ])
    mockJson('GET', '/api/recipes', [])
    mockJson('GET', MEALS_URL, [])
    mockJson('GET', '/api/meal-templates', [])
    // No POST /api/meals mock registered — a save attempt would throw.

    renderWithProviders(<MealPlanner />)

    await waitFor(() => expect(screen.getAllByRole('button', { name: /Dinner/ }).length).toBe(7))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Create Meal' })

    // Bob is the second person, so his "+ Ingredients" button is the second one.
    fireEvent.click(screen.getAllByRole('button', { name: /Ingredients/ })[1])
    fireEvent.click(await screen.findByRole('button', { name: /add ingredient/i }))
    fireEvent.change(screen.getByPlaceholderText('Unit'), { target: { value: 'cup' } })
    fireEvent.click(screen.getByRole('button', { name: 'Create Meal' }))

    await screen.findByText('Bob: Ingredient 1 has no name. Name it or remove the row.')
    expect(screen.getByRole('button', { name: 'Create Meal' })).toBeInTheDocument()
  })
})

describe('MealPlanner — delete a planned meal', () => {
  it('removes a meal via DELETE and the slot reverts to "+ Plan"', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [{
        food_type: 'recipe',
        person_id: 'p1',
        recipe_id: 'r-pasta',
        servings_count: 4,
        notes: null,
      }],
    })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)

    // Wait for the meal to render.
    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))

    // Open the Monday Dinner editor.
    const dinnerSlots = screen.getAllByRole('button', { name: /Dinner/ })
    fireEvent.click(dinnerSlots[0])
    await screen.findByRole('button', { name: 'Save Changes' })

    // Stage the DELETE + shadowed refetch (empty list).
    mockJson('DELETE', '/api/meals/m-existing', null, { status: 204 })
    mockJson('GET', MEALS_URL, [])

    // Two-step delete: click Delete, then confirm Yes.
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    fireEvent.click(screen.getByRole('button', { name: 'Yes' }))

    // Editor closes and Pasta disappears from the grid.
    await waitFor(() => {
      expect(screen.queryByText(/Pasta/)).not.toBeInTheDocument()
    })
  })
})

describe('MealPlanner — saving a meal that carries a day-of note', () => {
  it('sends the note it did not set back in the request body', async () => {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [{
        food_type: 'recipe',
        person_id: 'p1',
        recipe_id: 'r-pasta',
        servings_count: 4,
        notes: null,
        day_of_note: 'Reheat two squares for 90 seconds and add fruit',
      }],
    })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)
    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Save Changes' })

    mockJson('PUT', '/api/meals/m-existing', existingMeal)
    mockJson('GET', MEALS_URL, [existingMeal])
    fireEvent.click(screen.getByRole('button', { name: 'Save Changes' }))

    // The request body is the contract: the planner has no field for the
    // note, so it must carry the stored value through untouched.
    await waitFor(() => {
      const put = vi.mocked(global.fetch).mock.calls.find(([, init]) => init?.method === 'PUT')
      expect(put).toBeDefined()
      const body = JSON.parse(String(put?.[1]?.body)) as { servings: PersonServing[] }
      expect(body.servings).toEqual([expect.objectContaining({
        recipe_id: 'r-pasta',
        day_of_note: 'Reheat two squares for 90 seconds and add fruit',
      })])
    })
  })
})

describe('MealPlanner — editing a serving that carries a day-of note', () => {
  const NOTE = 'Reheat two squares for 90 seconds and add fruit'

  async function openEditorFor(servingsCount: number) {
    const alice = makePerson({ id: 'p1', name: 'Alice' })
    const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
    const soup = makeRecipe({ id: 'r-soup', name: 'Soup', servings: 4 })
    const existingMeal = makeMeal({
      id: 'm-existing',
      date: MONDAY,
      meal_type: 'Dinner',
      order_index: 2,
      servings: [{
        food_type: 'recipe',
        person_id: 'p1',
        recipe_id: 'r-pasta',
        servings_count: servingsCount,
        notes: null,
        day_of_note: NOTE,
      }],
    })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta, soup])
    mockJson('GET', MEALS_URL, [existingMeal])
    mockJson('GET', '/api/meal-templates', [])

    renderWithProviders(<MealPlanner />)
    await waitFor(() => expect(screen.getAllByText(/Pasta/).length).toBeGreaterThan(0))
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    await screen.findByRole('button', { name: 'Save Changes' })
    mockJson('PUT', '/api/meals/m-existing', existingMeal)
    mockJson('GET', MEALS_URL, [existingMeal])
    return existingMeal
  }

  async function savedServing(): Promise<PersonServing> {
    fireEvent.click(screen.getByRole('button', { name: 'Save Changes' }))
    let serving: PersonServing | undefined
    await waitFor(() => {
      const put = vi.mocked(global.fetch).mock.calls.find(([, init]) => init?.method === 'PUT')
      expect(put).toBeDefined()
      serving = (JSON.parse(String(put?.[1]?.body)) as { servings: PersonServing[] }).servings[0]
    })
    return serving as PersonServing
  }

  it("changing a serving's recipe drops its day-of note", async () => {
    await openEditorFor(4)
    const picker = screen.getByRole('combobox')
    fireEvent.focus(picker)
    fireEvent.click(await screen.findByRole('option', { name: 'Soup' }))

    const serving = await savedServing()
    expect(serving).toMatchObject({ recipe_id: 'r-soup' })
    expect((serving as { day_of_note?: string }).day_of_note ?? null).toBeNull()
  })

  it("changing a serving's servings count keeps its day-of note", async () => {
    await openEditorFor(4)
    fireEvent.change(screen.getByTitle('Servings count'), { target: { value: '2' } })

    const serving = await savedServing()
    expect(serving).toMatchObject({ recipe_id: 'r-pasta', servings_count: 2, day_of_note: NOTE })
  })
})

describe('MealPlanner — links to meal and prep pages', () => {
  const PREP_URL = `/api/prep-sessions?start=${MONDAY}&end=${SUNDAY}`
  const alice = makePerson({ id: 'p1', name: 'Alice' })
  const pasta = makeRecipe({ id: 'r-pasta', name: 'Pasta', servings: 4 })
  const meal = makeMeal({
    id: 'm-link',
    date: MONDAY,
    meal_type: 'Dinner',
    order_index: 2,
    servings: [{
      food_type: 'recipe',
      person_id: 'p1',
      recipe_id: 'r-pasta',
      servings_count: 4,
      notes: null,
    }],
  })

  function renderPlanner(sessions = [makePrepSession({ id: 's-sun', date: SUNDAY })]) {
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [meal])
    mockJson('GET', '/api/meal-templates', [])
    mockJson('GET', PREP_URL, sessions)
    return renderWithProviders(<MealPlanner />)
  }

  it('links a meal to its meal page', async () => {
    renderPlanner()
    const link = await screen.findByRole('link', { name: /Open Dinner meal page/ })
    expect(link).toHaveAttribute('href', '/meals/m-link')
    expect(screen.getAllByRole('link', { name: /Open .* meal page/ })).toHaveLength(1)
  })

  it('shows a prep session on its date linking to the prep page', async () => {
    renderPlanner()
    const link = await screen.findByRole('link', { name: /Sunday prep/ })
    expect(link).toHaveAttribute('href', '/prep/s-sun')
  })

  it('marks a skipped prep session with visible text', async () => {
    renderPlanner([
      makePrepSession({ id: 's-sun', date: SUNDAY, skipped_at: '2026-04-25T10:00:00Z' }),
    ])
    const link = await screen.findByRole('link', { name: /Sunday prep.*skipped/ })
    expect(link).toHaveTextContent('Sunday prep (skipped)')
  })

  it('says prep sessions failed to load and offers retry without hiding the planner', async () => {
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [meal])
    mockJson('GET', '/api/meal-templates', [])
    mockJson('GET', PREP_URL, { message: 'boom' }, { status: 500 })
    renderWithProviders(<MealPlanner />)
    expect(await screen.findByText("Couldn't load prep sessions")).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /Open Dinner meal page/ })).toBeInTheDocument()

    mockJson('GET', PREP_URL, [makePrepSession({ id: 's-sun', date: SUNDAY })])
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByRole('link', { name: /Sunday prep/ })).toBeInTheDocument()
    expect(screen.queryByText("Couldn't load prep sessions")).not.toBeInTheDocument()
  })

  it('names the day in a meal page link', async () => {
    renderPlanner()
    expect(await screen.findByRole('link', { name: 'Open Dinner meal page for Mon 4/20' }))
      .toHaveAttribute('href', '/meals/m-link')
  })

  it('an empty slot has no meal page link', async () => {
    const empty = makeMeal({ id: 'm-empty', date: MONDAY, meal_type: 'Lunch', order_index: 1 })
    mockJson('GET', '/api/people', [alice])
    mockJson('GET', '/api/recipes', [pasta])
    mockJson('GET', MEALS_URL, [meal, empty])
    mockJson('GET', '/api/meal-templates', [])
    mockJson('GET', PREP_URL, [])
    renderWithProviders(<MealPlanner />)
    await screen.findByRole('link', { name: /Open Dinner meal page/ })
    expect(screen.queryByRole('link', { name: /Open Lunch meal page/ })).not.toBeInTheDocument()
    expect(document.querySelector('a[href="/meals/m-empty"]')).toBeNull()
  })

  it("clicking a meal's edit control still opens the editor", async () => {
    renderPlanner()
    await screen.findByRole('link', { name: /Open Dinner meal page/ })
    fireEvent.click(screen.getAllByRole('button', { name: /Dinner/ })[0])
    expect(await screen.findByRole('button', { name: 'Save Changes' })).toBeInTheDocument()
  })
})
