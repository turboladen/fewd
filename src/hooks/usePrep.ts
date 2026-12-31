import { type QueryClient, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../lib/api'
import type { PrepSession, PrepTask, ServingPrep } from '../types/prep'

/** Fetches the prep state of every serving in a meal, in stored serving order. */
export function useMealPrep(id: string) {
  return useQuery({
    queryKey: ['meals', id, 'prep'],
    queryFn: () => api.get<ServingPrep[]>('/meals/' + id + '/prep'),
    enabled: !!id,
  })
}

export function usePrepSession(id: string) {
  return useQuery({
    queryKey: ['prep-sessions', id],
    queryFn: () => api.get<PrepSession>('/prep-sessions/' + id),
    enabled: !!id,
  })
}

export function usePrepSessions(start: string, end: string) {
  return useQuery({
    queryKey: ['prep-sessions', 'range', start, end],
    queryFn: () => api.get<PrepSession[]>('/prep-sessions?start=' + start + '&end=' + end),
    enabled: !!start && !!end,
  })
}

// A meal page derives its prep state from task completion and session skips, so
// every prep mutation refreshes both families of queries.
function invalidatePrep(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: ['prep-sessions'] })
  queryClient.invalidateQueries({ queryKey: ['meals'] })
}

// Every prep mutation counts itself in and out here, per client. The prep and
// meal queries are refetched once, when the last in-flight mutation settles, so
// a refetch never overwrites another mutation's optimistic state. The count is
// kept here rather than read from TanStack Query because mutation status changes
// after `onSettled` runs.
const inFlight = new WeakMap<QueryClient, number>()

function beginPrepMutation(queryClient: QueryClient) {
  inFlight.set(queryClient, (inFlight.get(queryClient) ?? 0) + 1)
}

function endPrepMutation(queryClient: QueryClient) {
  const remaining = Math.max((inFlight.get(queryClient) ?? 0) - 1, 0)
  inFlight.set(queryClient, remaining)
  if (remaining === 0) invalidatePrep(queryClient)
}

const TASK_COMPLETE_KEY = ['prep-tasks', 'complete']

interface TaskTick {
  sessionId: string
  taskId: string
  /** The task's text, which the caller uses to name the task in an error message. */
  taskText: string
  completed: boolean
}

function setTaskCompletedAt(
  queryClient: QueryClient,
  sessionId: string,
  taskId: string,
  completedAt: string | null,
) {
  queryClient.setQueryData<PrepSession>(['prep-sessions', sessionId], (session) =>
    session
      ? {
        ...session,
        tasks: session.tasks.map((t) => t.id === taskId ? { ...t, completed_at: completedAt } : t),
      }
      : session)
}

/**
 * Checks or unchecks one task, updating the cached session before the server answers.
 * Taps on the same task run one after another, so the server sees them in tap order;
 * taps on different tasks run in parallel. `onError` runs for every failed tick,
 * including ones that overlap a later tick.
 */
export function useSetTaskCompleted(
  taskId: string,
  onError?: (error: Error, tick: TaskTick) => void,
) {
  const queryClient = useQueryClient()

  return useMutation({
    mutationKey: TASK_COMPLETE_KEY,
    scope: { id: 'prep-task:' + taskId },
    mutationFn: ({ taskId, completed }: TaskTick) =>
      api.put<PrepTask>('/prep-tasks/' + taskId + '/complete', { completed }),
    onMutate: async ({ sessionId, taskId, completed }) => {
      beginPrepMutation(queryClient)
      const key = ['prep-sessions', sessionId]
      await queryClient.cancelQueries({ queryKey: key })
      const previousCompletedAt = queryClient.getQueryData<PrepSession>(key)?.tasks
        .find((t) => t.id === taskId)?.completed_at ?? null
      setTaskCompletedAt(
        queryClient,
        sessionId,
        taskId,
        completed ? new Date().toISOString() : null,
      )
      return { previousCompletedAt }
    },
    // Only the failed task is restored, so another task's optimistic state stays.
    onError: (error, tick, context) => {
      setTaskCompletedAt(
        queryClient,
        tick.sessionId,
        tick.taskId,
        context?.previousCompletedAt ?? null,
      )
      onError?.(error, tick)
    },
    onSettled: () => endPrepMutation(queryClient),
  })
}

/** Skips a session, or undoes the skip. */
export function useSetPrepSessionSkipped() {
  const queryClient = useQueryClient()

  return useMutation({
    mutationFn: ({ id, skipped }: { id: string; skipped: boolean }) =>
      api.put<PrepSession>('/prep-sessions/' + id, { skipped }),
    onMutate: () => beginPrepMutation(queryClient),
    // The page shows the saved skip even when the refetch that follows fails. Only
    // `skipped_at` is taken from the response, because the cached tasks may hold a
    // tick that is still in flight, which the response predates.
    onSuccess: (session, { id }) => {
      queryClient.setQueryData<PrepSession>(
        ['prep-sessions', id],
        (cached) => cached ? { ...cached, skipped_at: session.skipped_at } : session,
      )
    },
    onSettled: () => endPrepMutation(queryClient),
  })
}
