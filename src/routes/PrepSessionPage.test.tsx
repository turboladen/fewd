import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeMeal, makePrepSession, makePrepTask, makeRecipe } from '../test/factories'
import { installFetchMock, mockJson, resetFetchMock } from '../test/fetchMock'
import { renderWithProviders } from '../test/renderWithProviders'
import type { PrepSession } from '../types/prep'
import { PrepSessionPage } from './PrepSessionPage'

beforeEach(() => installFetchMock())
afterEach(() => resetFetchMock())

const done = '2026-04-26T10:00:00Z'

function renderSession(session: PrepSession | 'missing') {
  if (session === 'missing') {
    mockJson('GET', '/api/prep-sessions/s1', { message: 'Prep session not found' }, {
      status: 404,
    })
  } else {
    mockJson('GET', '/api/prep-sessions/s1', session)
  }
  return renderWithProviders(
    <Routes>
      <Route path='/prep/:id' element={<PrepSessionPage />} />
    </Routes>,
    { initialPath: '/prep/s1' },
  )
}

function threeTasks() {
  return makePrepSession({
    tasks: [
      makePrepTask({ id: 't1', order_index: 0, text: 'Chop the onions', duration_minutes: 10 }),
      makePrepTask({ id: 't2', order_index: 1, text: 'Brown the beef', duration_minutes: 20 }),
      makePrepTask({ id: 't3', order_index: 2, text: 'Cool the sauce' }),
    ],
  })
}

// Stages the refetch that follows a mutation, which the server answers with the saved state.
function stageRefetch(session: PrepSession) {
  mockJson('GET', '/api/prep-sessions/s1', session)
}

function withDone(session: PrepSession, taskId: string, completedAt: string | null) {
  return {
    ...session,
    tasks: session.tasks.map((t) => t.id === taskId ? { ...t, completed_at: completedAt } : t),
  }
}

function putCalls(url: string) {
  return vi.mocked(global.fetch).mock.calls.filter(([input, init]) =>
    String(input) === url && init?.method === 'PUT'
  )
}

// Holds every task PUT until the test settles it, so the order of responses is fixed.
function deferTaskPuts() {
  const spy = vi.mocked(global.fetch)
  const original = spy.getMockImplementation()
  if (!original) throw new Error('fetch mock is not installed')
  const pending = new Map<string, (r: { status: number; body: unknown }) => void>()
  spy.mockImplementation(async (input, init) => {
    const url = String(input)
    if (init?.method === 'PUT' && /^\/api\/prep-(tasks|sessions)\//.test(url)) {
      const r = await new Promise<{ status: number; body: unknown }>((resolve) =>
        pending.set(url, resolve)
      )
      return new Response(JSON.stringify(r.body), {
        status: r.status,
        headers: { 'Content-Type': 'application/json' },
      })
    }
    return original(input, init)
  })
  return {
    settle(taskId: string, status: number, body: unknown = {}) {
      const resolve = pending.get(`/api/prep-tasks/${taskId}/complete`)
      if (!resolve) throw new Error(`no pending PUT for ${taskId}`)
      resolve({ status, body })
    },
    settleSkip(status: number, body: unknown = {}) {
      const resolve = pending.get('/api/prep-sessions/s1')
      if (!resolve) throw new Error('no pending skip PUT')
      resolve({ status, body })
    },
  }
}

function sessionGets() {
  return vi.mocked(global.fetch).mock.calls.filter(([input, init]) =>
    String(input) === '/api/prep-sessions/s1' && (init?.method ?? 'GET') === 'GET'
  )
}

async function tickBoth() {
  const first = await screen.findByRole('checkbox', { name: 'Chop the onions' })
  const second = screen.getByRole('checkbox', { name: 'Brown the beef' })
  fireEvent.click(first)
  fireEvent.click(second)
  await waitFor(() => expect(putCalls('/api/prep-tasks/t2/complete')).toHaveLength(1))
  expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1)
  return { first, second }
}

describe('PrepSessionPage — overlapping ticks', () => {
  it('two quick ticks: the first failing says so and leaves the second ticked', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    const { first, second } = await tickBoth()
    puts.settle('t1', 500, { message: 'boom' })
    expect(await screen.findByRole('alert')).toHaveTextContent('Chop the onions')
    await waitFor(() => expect(first).not.toBeChecked())
    expect(second).toBeChecked()
    mockJson('GET', '/api/prep-sessions/s1', withDone(threeTasks(), 't2', done))
    puts.settle('t2', 200, { ...threeTasks().tasks[1], completed_at: done })
    await waitFor(() => expect(sessionGets().length).toBeGreaterThan(1))
    expect(second).toBeChecked()
  })

  it('two failed ticks leave both unticked and name both tasks', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    const { first, second } = await tickBoth()
    puts.settle('t1', 500, { message: 'boom' })
    puts.settle('t2', 500, { message: 'boom' })
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Chop the onions')
      expect(screen.getByRole('alert')).toHaveTextContent('Brown the beef')
    })
    expect(first).not.toBeChecked()
    expect(second).not.toBeChecked()
  })

  it('a tick still in flight is not un-ticked by an earlier tick settling', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    const { first, second } = await tickBoth()
    const getsBefore = sessionGets().length
    puts.settle('t1', 200, { ...threeTasks().tasks[0], completed_at: done })
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(sessionGets()).toHaveLength(getsBefore)
    expect(first).toBeChecked()
    expect(second).toBeChecked()
    mockJson(
      'GET',
      '/api/prep-sessions/s1',
      withDone(withDone(threeTasks(), 't1', done), 't2', done),
    )
    puts.settle('t2', 200, { ...threeTasks().tasks[1], completed_at: done })
    await waitFor(() => expect(sessionGets()).toHaveLength(getsBefore + 1))
    expect(second).toBeChecked()
  })
})

describe('PrepSessionPage — one refetch after the last change', () => {
  it('a skip settling first does not un-tick a tick still in flight', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    fireEvent.click(box)
    await waitFor(() => expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1))
    fireEvent.click(screen.getByRole('button', { name: 'Skip this session' }))
    await waitFor(() => expect(putCalls('/api/prep-sessions/s1')).toHaveLength(1))
    const getsBefore = sessionGets().length
    puts.settleSkip(200, { ...threeTasks(), skipped_at: done })
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(sessionGets()).toHaveLength(getsBefore)
    expect(box).toBeChecked()
    mockJson('GET', '/api/prep-sessions/s1', {
      ...withDone(threeTasks(), 't1', done),
      skipped_at: done,
    })
    puts.settle('t1', 200, { ...threeTasks().tasks[0], completed_at: done })
    await waitFor(() => expect(sessionGets()).toHaveLength(getsBefore + 1))
    expect(box).toBeChecked()
  })

  it('two ticks settling together still refetch once', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    await tickBoth()
    const getsBefore = sessionGets().length
    mockJson(
      'GET',
      '/api/prep-sessions/s1',
      withDone(withDone(threeTasks(), 't1', done), 't2', done),
    )
    puts.settle('t1', 200, { ...threeTasks().tasks[0], completed_at: done })
    puts.settle('t2', 200, { ...threeTasks().tasks[1], completed_at: done })
    await waitFor(() => expect(sessionGets()).toHaveLength(getsBefore + 1))
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(sessionGets()).toHaveLength(getsBefore + 1)
  })
})

describe('PrepSessionPage', () => {
  it('lists tasks in order with their durations', async () => {
    renderSession(threeTasks())
    const items = await screen.findAllByRole('listitem')
    expect(items).toHaveLength(3)
    expect(items[0]).toHaveTextContent('Chop the onions')
    expect(items[0]).toHaveTextContent('10 min')
    expect(items[1]).toHaveTextContent('Brown the beef')
    expect(items[1]).toHaveTextContent('20 min')
    expect(items[2]).toHaveTextContent('Cool the sauce')
    expect(screen.getByRole('heading', { name: 'Sunday prep' })).toBeInTheDocument()
  })

  it('shows the notes and the minutes still to go', async () => {
    renderSession({ ...threeTasks(), notes: 'Use the big pot' })
    expect(await screen.findByText('Use the big pot')).toBeInTheDocument()
    expect(screen.getByText(/30 min left/)).toHaveTextContent(/\d · 30 min left$/)
  })

  it('checking a task sends completed true and shows it done', async () => {
    renderSession(threeTasks())
    mockJson('PUT', '/api/prep-tasks/t1/complete', { ...threeTasks().tasks[0], completed_at: done })
    stageRefetch(withDone(threeTasks(), 't1', done))
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    expect(box).not.toBeChecked()
    fireEvent.click(box)
    await waitFor(() => expect(box).toBeChecked())
    await waitFor(() => expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1))
    expect(JSON.parse(String(putCalls('/api/prep-tasks/t1/complete')[0][1]?.body))).toEqual({
      completed: true,
    })
  })

  it('unchecking a task sends completed false', async () => {
    const session = threeTasks()
    session.tasks[0].completed_at = done
    renderSession(session)
    mockJson('PUT', '/api/prep-tasks/t1/complete', { ...session.tasks[0], completed_at: null })
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    expect(box).toBeChecked()
    fireEvent.click(box)
    await waitFor(() => expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1))
    expect(JSON.parse(String(putCalls('/api/prep-tasks/t1/complete')[0][1]?.body))).toEqual({
      completed: false,
    })
  })

  it('rolls a task back and says so when the request fails', async () => {
    renderSession(threeTasks())
    mockJson('PUT', '/api/prep-tasks/t1/complete', { message: 'boom' }, { status: 500 })
    // The refetch after the failure also fails, so the cache keeps whatever the rollback left.
    mockJson('GET', '/api/prep-sessions/s1', { message: 'boom' }, { status: 500 })
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    fireEvent.click(box)
    expect(await screen.findByRole('alert')).toHaveTextContent(/couldn't save/i)
    await waitFor(() => expect(box).not.toBeChecked())
  })

  it('invalidates the prep-session and meal-prep queries after a change', async () => {
    const { client } = renderSession(threeTasks())
    mockJson('PUT', '/api/prep-tasks/t1/complete', { ...threeTasks().tasks[0], completed_at: done })
    const spy = vi.spyOn(client, 'invalidateQueries')
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Chop the onions' }))
    await waitFor(() => {
      expect(spy).toHaveBeenCalledWith({ queryKey: ['prep-sessions'] })
      expect(spy).toHaveBeenCalledWith({ queryKey: ['meals'] })
    })
  })

  it('marks the first incomplete task as current', async () => {
    const session = threeTasks()
    session.tasks[0].completed_at = done
    renderSession(session)
    await screen.findAllByRole('listitem')
    const items = screen.getAllByRole('listitem')
    expect(items[0]).not.toHaveAttribute('aria-current')
    expect(items[1]).toHaveAttribute('aria-current', 'step')
    expect(items[2]).not.toHaveAttribute('aria-current')
  })

  it('skip sends skipped true and offers undo', async () => {
    renderSession(threeTasks())
    mockJson('PUT', '/api/prep-sessions/s1', { ...threeTasks(), skipped_at: done })
    stageRefetch({ ...threeTasks(), skipped_at: done })
    fireEvent.click(await screen.findByRole('button', { name: 'Skip this session' }))
    await waitFor(() => expect(putCalls('/api/prep-sessions/s1')).toHaveLength(1))
    expect(JSON.parse(String(putCalls('/api/prep-sessions/s1')[0][1]?.body))).toEqual({
      skipped: true,
    })
    expect(await screen.findByText(/session was skipped/i)).toBeInTheDocument()
    mockJson('PUT', '/api/prep-sessions/s1', threeTasks())
    fireEvent.click(screen.getByRole('button', { name: 'Undo skip' }))
    await waitFor(() => expect(putCalls('/api/prep-sessions/s1')).toHaveLength(2))
    expect(JSON.parse(String(putCalls('/api/prep-sessions/s1')[1][1]?.body))).toEqual({
      skipped: false,
    })
  })

  it('shows the session as skipped when the refetch after a skip fails', async () => {
    renderSession(threeTasks())
    mockJson('PUT', '/api/prep-sessions/s1', { ...threeTasks(), skipped_at: done })
    mockJson('GET', '/api/prep-sessions/s1', { message: 'boom' }, { status: 500 })
    fireEvent.click(await screen.findByRole('button', { name: 'Skip this session' }))
    await waitFor(() => expect(sessionGets().length).toBeGreaterThan(1))
    expect(await screen.findByText(/session was skipped/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Undo skip' })).toBeInTheDocument()
  })

  it('two taps on one task reach the server in tap order', async () => {
    renderSession(threeTasks())
    const puts = deferTaskPuts()
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    fireEvent.click(box)
    await waitFor(() => expect(box).toBeChecked())
    fireEvent.click(box)
    await waitFor(() => expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1))
    const bodyOf = (n: number) =>
      JSON.parse(String(putCalls('/api/prep-tasks/t1/complete')[n][1]?.body))
    expect(bodyOf(0)).toEqual({ completed: true })
    // The second tap waits for the first request to settle.
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(1)
    puts.settle('t1', 200, { ...threeTasks().tasks[0], completed_at: done })
    await waitFor(() => expect(putCalls('/api/prep-tasks/t1/complete')).toHaveLength(2))
    expect(bodyOf(1)).toEqual({ completed: false })
    puts.settle('t1', 200, threeTasks().tasks[0])
  })

  it('sends taps on different tasks without waiting for each other', async () => {
    renderSession(threeTasks())
    deferTaskPuts()
    await tickBoth()
  })

  it('a skipped session still lets a task be checked', async () => {
    renderSession({ ...threeTasks(), skipped_at: done })
    mockJson('PUT', '/api/prep-tasks/t1/complete', { ...threeTasks().tasks[0], completed_at: done })
    stageRefetch(withDone({ ...threeTasks(), skipped_at: done }, 't1', done))
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    expect(box).toBeEnabled()
    fireEvent.click(box)
    await waitFor(() => expect(box).toBeChecked())
    expect(screen.getByRole('button', { name: 'Undo skip' })).toBeInTheDocument()
  })

  it('shows an all-done state when every task is complete', async () => {
    const session = threeTasks()
    session.tasks.forEach((t) => t.completed_at = done)
    renderSession(session)
    expect(await screen.findByText('All done')).toBeInTheDocument()
    expect(screen.queryByText(/min left/)).not.toBeInTheDocument()
    expect(document.querySelector('[aria-current]')).toBeNull()
  })

  it("links a task's recipe by its slug", async () => {
    const session = makePrepSession({
      tasks: [makePrepTask({ text: 'Brown the beef', recipe_id: 'r1', meal_ids: ['m1'] })],
    })
    mockJson('GET', '/api/recipes', [
      makeRecipe({ id: 'r1', slug: 'chili-con-carne', name: 'Chili' }),
    ])
    mockJson(
      'GET',
      '/api/meals/m1',
      makeMeal({ id: 'm1', date: '2026-04-27', meal_type: 'Dinner' }),
    )
    renderSession(session)
    const recipe = await screen.findByRole('link', { name: 'Chili' })
    expect(recipe).toHaveAttribute('href', '/recipes/chili-con-carne')
    const meal = await screen.findByRole('link', { name: /Dinner/ })
    expect(meal).toHaveAttribute('href', '/meals/m1')
    expect(meal).toHaveTextContent(/Apr 27/)
  })

  it('renders a task whose recipe is gone without a recipe link', async () => {
    const session = makePrepSession({
      tasks: [makePrepTask({ text: 'Brown the beef', recipe_id: 'gone', meal_ids: ['m1'] })],
    })
    mockJson('GET', '/api/recipes', [makeRecipe({ id: 'r1', slug: 'chili', name: 'Chili' })])
    mockJson('GET', '/api/meals/m1', makeMeal({ id: 'm1', meal_type: 'Dinner' }))
    const { client } = renderSession(session)
    const item = (await screen.findAllByRole('listitem'))[0]
    expect(await within(item).findByRole('link', { name: /Dinner/ })).toBeInTheDocument()
    // The recipe list has loaded without that recipe before the absence is asserted.
    await waitFor(() => expect(client.getQueryState(['recipes'])?.status).toBe('success'))
    expect(within(item).getByText('Brown the beef')).toBeInTheDocument()
    expect(within(item).queryByRole('link', { name: /recipes|gone/ })).not.toBeInTheDocument()
    expect(item.querySelector('a[href="/recipes/gone"]')).toBeNull()
  })

  it('renders a task whose meal is gone without a meal link', async () => {
    const session = makePrepSession({
      tasks: [makePrepTask({ text: 'Brown the beef', recipe_id: 'r1', meal_ids: ['gone'] })],
    })
    mockJson('GET', '/api/recipes', [makeRecipe({ id: 'r1', slug: 'chili', name: 'Chili' })])
    mockJson('GET', '/api/meals/gone', { message: 'Meal not found' }, { status: 404 })
    const { client } = renderSession(session)
    expect(await screen.findByRole('link', { name: 'Chili' })).toBeInTheDocument()
    // The meal request has answered 404 before the absence is asserted.
    await waitFor(() => expect(client.getQueryState(['meals', 'gone'])?.status).toBe('error'))
    expect(document.querySelector('a[href="/meals/gone"]')).toBeNull()
  })

  it('shows not-found when the session is deleted while open', async () => {
    renderSession(threeTasks())
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    mockJson('PUT', '/api/prep-tasks/t1/complete', { message: 'Prep task not found' }, {
      status: 404,
    })
    mockJson('GET', '/api/prep-sessions/s1', { message: 'Prep session not found' }, {
      status: 404,
    })
    fireEvent.click(box)
    expect(await screen.findByText('Prep session not found')).toBeInTheDocument()
  })

  it('says the session changed when a tick fails with 404', async () => {
    renderSession(threeTasks())
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    mockJson('PUT', '/api/prep-tasks/t1/complete', { message: 'Prep task not found' }, {
      status: 404,
    })
    // The refetch still answers, so the page stays up to show the message.
    fireEvent.click(box)
    expect(await screen.findByRole('alert')).toHaveTextContent(/session changed.*refreshed/i)
  })

  it('keeps the cached list when a refetch fails with a server error', async () => {
    renderSession(threeTasks())
    const box = await screen.findByRole('checkbox', { name: 'Chop the onions' })
    mockJson('PUT', '/api/prep-tasks/t1/complete', { ...threeTasks().tasks[0], completed_at: done })
    mockJson('GET', '/api/prep-sessions/s1', { message: 'boom' }, { status: 500 })
    fireEvent.click(box)
    await waitFor(() => expect(sessionGets().length).toBeGreaterThan(1))
    await waitFor(() => expect(box).toBeChecked())
    expect(screen.getByText('Chop the onions')).toBeInTheDocument()
  })

  it('shows a not-found state for an unknown session', async () => {
    renderSession('missing')
    expect(await screen.findByText('Prep session not found')).toBeInTheDocument()
  })
})
