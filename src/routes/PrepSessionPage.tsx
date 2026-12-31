import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { EmptyState } from '../components/EmptyState'
import { useMeal } from '../hooks/useMeals'
import { usePrepSession, useSetPrepSessionSkipped, useSetTaskCompleted } from '../hooks/usePrep'
import { useRecipes } from '../hooks/useRecipes'
import { ApiError } from '../lib/api'
import type { PrepTask } from '../types/prep'

const linkClass =
  'inline-flex items-center min-h-11 px-3 rounded-full bg-primary-50 text-primary-700 text-sm'

function formatDate(date: string, options: Intl.DateTimeFormatOptions): string {
  const [y, m, d] = date.split('-').map(Number)
  if (!y || !m || !d) return date
  return new Date(y, m - 1, d).toLocaleDateString(undefined, options)
}

// A task stores its recipe's row id, while the recipe page is addressed by slug, so
// the recipe is found by id in the list. A recipe missing from it gets no link.
function RecipeLink({ id }: { id: string }) {
  const { data: recipes } = useRecipes()
  const recipe = recipes?.find((r) => r.id === id)
  if (!recipe) return null
  return <Link to={`/recipes/${recipe.slug}`} className={linkClass}>{recipe.name}</Link>
}

function MealLink({ id }: { id: string }) {
  const { data: meal } = useMeal(id)
  if (!meal) return null
  const when = formatDate(meal.date, { month: 'short', day: 'numeric' })
  return <Link to={`/meals/${id}`} className={linkClass}>{meal.meal_type}, {when}</Link>
}

function TaskRow({ task, sessionId, current, onError }: {
  task: PrepTask
  sessionId: string
  current: boolean
  onError: (error: Error, tick: { taskText: string }) => void
}) {
  const setCompleted = useSetTaskCompleted(task.id, onError)
  const onToggle = (completed: boolean) =>
    setCompleted.mutate({ sessionId, taskId: task.id, taskText: task.text, completed })
  const done = task.completed_at !== null
  return (
    <li
      aria-current={current ? 'step' : undefined}
      className={`rounded-xl border p-3 space-y-2 ${
        current
          ? 'border-primary-500 bg-primary-50 ring-2 ring-primary-300'
          : done
          ? 'border-stone-200 bg-stone-50'
          : 'border-stone-200 bg-white'
      }`}
    >
      <div className='flex items-center gap-3'>
        <label className='flex flex-1 items-center gap-4 min-h-14 cursor-pointer'>
          <input
            type='checkbox'
            checked={done}
            onChange={(e) => onToggle(e.target.checked)}
            className='h-8 w-8 shrink-0 accent-primary-600'
          />
          <span
            className={`${current ? 'text-xl font-medium' : 'text-lg'} ${
              done ? 'line-through text-stone-400' : 'text-stone-800'
            }`}
          >
            {task.text}
          </span>
        </label>
        {task.duration_minutes !== null && (
          <span className='text-sm text-stone-500 whitespace-nowrap'>
            {task.duration_minutes} min
          </span>
        )}
      </div>
      {(task.recipe_id || task.meal_ids.length > 0) && (
        <div className='flex flex-wrap gap-2 pl-12'>
          {task.recipe_id && <RecipeLink id={task.recipe_id} />}
          {task.meal_ids.map((id) => <MealLink key={id} id={id} />)}
        </div>
      )}
    </li>
  )
}

export function PrepSessionPage() {
  const { id } = useParams<{ id: string }>()
  const { data: session, isPending, error } = usePrepSession(id ?? '')
  const [saveErrors, setSaveErrors] = useState<string[]>([])
  const addSaveError = (message: string) => setSaveErrors((prev) => [...prev, message])
  const onTaskError = (error: Error, tick: { taskText: string }) => {
    const task = tick.taskText
    const notFound = error instanceof ApiError && error.status === 404
    addSaveError(
      notFound
        ? `We couldn't save "${task}". This session changed, so the list was refreshed.`
        : `We couldn't save "${task}". It was put back the way it was.`,
    )
  }
  const setSkipped = useSetPrepSessionSkipped()

  if (isPending) {
    return <div className='p-6 text-stone-500 animate-pulse'>Loading prep session...</div>
  }

  // A session deleted while the page is open answers 404 to the refetch. Any other
  // failed refetch keeps the cached session on screen.
  if (error instanceof ApiError && error.status === 404) {
    return (
      <div className='p-6'>
        <EmptyState
          emoji='🔍'
          title='Prep session not found'
          description="We couldn't find this prep session. It may have been deleted."
        />
      </div>
    )
  }
  if (!session) {
    return (
      <div className='p-6'>
        <EmptyState emoji='⚠️' title='Failed to load prep session' description={String(error)} />
      </div>
    )
  }

  const tasks = [...session.tasks].sort((a, b) => a.order_index - b.order_index)
  const outstanding = tasks.filter((t) => t.completed_at === null)
  const current = outstanding[0]
  const minutesLeft = outstanding.reduce((sum, t) => sum + (t.duration_minutes ?? 0), 0)
  const skipped = session.skipped_at !== null

  const skip = (value: boolean) => {
    setSaveErrors([])
    setSkipped.mutate(
      { id: session.id, skipped: value },
      {
        onError: () =>
          addSaveError(value ? "We couldn't skip this session." : "We couldn't undo the skip."),
      },
    )
  }

  return (
    <div className='p-4 sm:p-6 max-w-2xl mx-auto space-y-4'>
      <header className='space-y-1'>
        <h1 className='font-heading text-2xl text-stone-800'>{session.title}</h1>
        <p className='text-sm text-stone-500'>
          {formatDate(session.date, { weekday: 'long', month: 'long', day: 'numeric' })}
          {minutesLeft > 0 && ` · ${minutesLeft} min left`}
        </p>
        {session.notes && <p className='text-stone-700 whitespace-pre-wrap'>{session.notes}</p>}
      </header>

      {saveErrors.length > 0 && (
        <div role='alert' className='panel-error text-red-700 flex items-start gap-3'>
          <div className='flex-1 space-y-1'>
            {saveErrors.map((message, i) => <p key={i}>{message}</p>)}
          </div>
          <button
            type='button'
            className='btn btn-sm btn-outline min-h-11'
            onClick={() =>
              setSaveErrors([])}
          >
            Dismiss
          </button>
        </div>
      )}

      {skipped && (
        <div className='panel-warning flex flex-wrap items-center gap-3'>
          <p className='flex-1 text-amber-800'>
            This session was skipped, so this week's meal pages show full recipes. Tasks you tick
            off still count.
          </p>
          <button
            type='button'
            className='btn btn-md btn-outline min-h-11'
            disabled={setSkipped.isPending}
            onClick={() => skip(false)}
          >
            Undo skip
          </button>
        </div>
      )}

      {tasks.length > 0 && !current && (
        <div className='panel-primary text-center space-y-1'>
          <p className='text-xl font-heading text-primary-800'>All done</p>
          <p className='text-primary-700'>Every task in this session is complete.</p>
        </div>
      )}

      <ol className='space-y-3'>
        {tasks.map((task) => (
          <TaskRow
            key={task.id}
            task={task}
            sessionId={session.id}
            current={task.id === current?.id}
            onError={onTaskError}
          />
        ))}
      </ol>
      {tasks.length === 0 && <p className='text-stone-500'>This session has no tasks.</p>}

      {!skipped && (
        <button
          type='button'
          className='btn btn-md btn-outline min-h-11 w-full'
          disabled={setSkipped.isPending}
          onClick={() => skip(true)}
        >
          Skip this session
        </button>
      )}
    </div>
  )
}
