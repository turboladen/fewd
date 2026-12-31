/** One task in a prep session. Mirrors the server's `PrepTaskDto`. */
export interface PrepTask {
  id: string
  order_index: number
  text: string
  duration_minutes: number | null
  recipe_id: string | null
  meal_ids: string[]
  person_ids: string[]
  /** An ISO timestamp once the task is done; null while it is outstanding. */
  completed_at: string | null
}

/** A dated block of make-ahead work. Mirrors the server's `PrepSessionDto`. */
export interface PrepSession {
  id: string
  date: string
  title: string
  notes: string | null
  /** An ISO timestamp when the session was skipped; null otherwise. */
  skipped_at: string | null
  tasks: PrepTask[]
}

/** A prep task that applies to a serving and is not yet complete. */
export interface OutstandingTask {
  session_id: string
  task_id: string
  text: string
  /** True when the task's session was skipped, so the task will not be done there. */
  session_skipped: boolean
}

export type ServingPrepState = 'prepped' | 'not_prepped' | 'none_planned'

/** One serving's prep state for a meal, in the meal's stored serving order. */
export interface ServingPrep {
  person_id: string
  /** The serving's recipe id; null for an ad-hoc serving. */
  recipe_id: string | null
  state: ServingPrepState
  outstanding: OutstandingTask[]
}
