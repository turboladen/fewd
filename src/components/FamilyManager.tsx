import { useEffect, useState } from 'react'
import { useCreatePerson, useDeletePerson, usePeople, useUpdatePerson } from '../hooks/usePeople'
import type { CreatePersonDto, Person, UpdatePersonDto } from '../types/person'
import { parsePerson } from '../types/person'
import { clearableField } from '../utils/clearableField'
import { EmptyState } from './EmptyState'
import { IconEdit, IconPlus, IconTrash } from './Icon'
import { RecipeMarkdown } from './RecipeMarkdown'
import { TagInput } from './TagInput'
import { useToast } from './Toast'

interface PersonFormData {
  name: string
  birthdate: string
  dietary_goals: string
  dislikes: string[]
  favorites: string[]
  notes: string
  drink_preferences: string[]
  drink_dislikes: string[]
  // Target inputs hold text so an emptied field can be told from a typed 0.
  calorie_target: string
  protein_target_grams: string
  carbs_target_grams: string
  fat_target_grams: string
}

const emptyForm: PersonFormData = {
  name: '',
  birthdate: '',
  dietary_goals: '',
  dislikes: [],
  favorites: [],
  notes: '',
  drink_preferences: [],
  drink_dislikes: [],
  calorie_target: '',
  protein_target_grams: '',
  carbs_target_grams: '',
  fat_target_grams: '',
}

const TARGET_FIELDS = [
  { key: 'calorie_target', label: 'Calories', max: 10000 },
  { key: 'protein_target_grams', label: 'Protein (g)', max: 1000 },
  { key: 'carbs_target_grams', label: 'Carbs (g)', max: 1000 },
  { key: 'fat_target_grams', label: 'Fat (g)', max: 1000 },
] as const

function targetText(value: number | null): string {
  return value === null ? '' : String(value)
}

function parseTarget(text: string): number | undefined {
  return text.trim() === '' ? undefined : Number(text)
}

function targetsSummary(person: Person): string {
  return [
    person.calorie_target !== null ? `${person.calorie_target} kcal` : null,
    person.protein_target_grams !== null ? `${person.protein_target_grams} g protein` : null,
    person.carbs_target_grams !== null ? `${person.carbs_target_grams} g carbs` : null,
    person.fat_target_grams !== null ? `${person.fat_target_grams} g fat` : null,
  ].filter((part) => part !== null).join(', ')
}

function renderPrefRow(label: string, values: string[], margin = 'mt-1') {
  return values.length > 0 && (
    <div className={margin}>
      <span className='text-sm font-medium'>{label}:</span>
      <span className='text-sm text-stone-600 ml-1'>{values.join(', ')}</span>
    </div>
  )
}

function PersonForm({
  initialData,
  onSubmit,
  onCancel,
  submitLabel,
}: {
  initialData: PersonFormData
  onSubmit: (data: PersonFormData) => void
  onCancel: () => void
  submitLabel: string
}) {
  const [form, setForm] = useState<PersonFormData>(initialData)

  const isValid = form.name.trim() !== '' && form.birthdate !== ''

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (!isValid) return
    onSubmit(form)
  }

  return (
    <form onSubmit={handleSubmit} className='space-y-3'>
      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Name
        </label>
        <input
          type='text'
          required
          value={form.name}
          onChange={(e) => setForm({ ...form, name: e.target.value })}
          className='input w-full'
        />
      </div>
      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Birthdate
        </label>
        <input
          type='date'
          required
          value={form.birthdate}
          onChange={(e) => setForm({ ...form, birthdate: e.target.value })}
          className='input w-full'
        />
      </div>
      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Dietary Goals
        </label>
        <input
          type='text'
          value={form.dietary_goals}
          onChange={(e) => setForm({ ...form, dietary_goals: e.target.value })}
          placeholder='e.g., More protein, less sugar'
          className='input w-full'
        />
      </div>
      <TagInput
        label='Favorites'
        value={form.favorites}
        onChange={(favorites) => setForm({ ...form, favorites })}
      />
      <TagInput
        label='Dislikes'
        value={form.dislikes}
        onChange={(dislikes) => setForm({ ...form, dislikes })}
      />
      <TagInput
        label='Drink Preferences'
        value={form.drink_preferences}
        onChange={(drink_preferences) => setForm({ ...form, drink_preferences })}
        placeholder='e.g., bourbon, tiki, sour (press Enter)'
      />
      <TagInput
        label='Drink Dislikes'
        value={form.drink_dislikes}
        onChange={(drink_dislikes) => setForm({ ...form, drink_dislikes })}
        placeholder='e.g., anise, overly sweet (press Enter)'
      />
      <fieldset>
        <legend className='block text-sm font-medium text-stone-700 mb-1'>
          Daily Targets
        </legend>
        <div className='grid grid-cols-2 gap-2'>
          {TARGET_FIELDS.map(({ key, label, max }) => (
            <label key={key} className='text-sm text-stone-600'>
              {label}
              <input
                type='number'
                min={1}
                max={max}
                step={1}
                value={form[key]}
                onChange={(e) =>
                  setForm({ ...form, [key]: e.target.value })}
                className='input w-full'
              />
            </label>
          ))}
        </div>
      </fieldset>
      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Notes
        </label>
        <textarea
          value={form.notes}
          onChange={(e) => setForm({ ...form, notes: e.target.value })}
          className='input w-full'
          rows={2}
        />
      </div>
      <div className='flex gap-2'>
        <button
          type='submit'
          disabled={!isValid}
          className='btn-md btn-primary'
        >
          {submitLabel}
        </button>
        <button
          type='button'
          onClick={onCancel}
          className='btn-md btn-outline'
        >
          Cancel
        </button>
      </div>
    </form>
  )
}

export function FamilyManager() {
  const { data: people, isLoading, error } = usePeople()
  const createMutation = useCreatePerson()
  const updateMutation = useUpdatePerson()
  const deleteMutation = useDeletePerson()
  const { toast } = useToast()

  const [isAdding, setIsAdding] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)
  // This holds the person as the edit form opened on them.
  const [editingLoaded, setEditingLoaded] = useState<Person | null>(null)
  const [confirmingDeleteId, setConfirmingDeleteId] = useState<string | null>(null)

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (confirmingDeleteId) {
          setConfirmingDeleteId(null)
        } else if (editingId) {
          setEditingId(null)
        } else if (isAdding) {
          setIsAdding(false)
        }
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [editingId, isAdding, confirmingDeleteId])

  const handleCreate = (formData: PersonFormData) => {
    const dto: CreatePersonDto = {
      name: formData.name,
      birthdate: formData.birthdate,
      dislikes: formData.dislikes,
      favorites: formData.favorites,
      dietary_goals: formData.dietary_goals || undefined,
      notes: formData.notes || undefined,
      drink_preferences: formData.drink_preferences.length > 0
        ? formData.drink_preferences
        : undefined,
      drink_dislikes: formData.drink_dislikes.length > 0 ? formData.drink_dislikes : undefined,
      calorie_target: parseTarget(formData.calorie_target),
      protein_target_grams: parseTarget(formData.protein_target_grams),
      carbs_target_grams: parseTarget(formData.carbs_target_grams),
      fat_target_grams: parseTarget(formData.fat_target_grams),
    }
    createMutation.mutate(dto, {
      onSuccess: () => {
        setIsAdding(false)
        toast('Family member added')
      },
    })
  }

  const handleUpdate = (person: Person, formData: PersonFormData) => {
    const id = person.id
    const opened = editingLoaded?.id === id ? editingLoaded : person
    const dto: UpdatePersonDto = {
      name: formData.name,
      birthdate: formData.birthdate,
      dislikes: formData.dislikes,
      favorites: formData.favorites,
      // An emptied field is sent as null only when it held a value when the
      // form opened, so a value another client wrote meanwhile survives.
      dietary_goals: clearableField(formData.dietary_goals, opened.dietary_goals),
      notes: clearableField(formData.notes, opened.notes),
      drink_preferences: formData.drink_preferences,
      drink_dislikes: formData.drink_dislikes,
      calorie_target: clearableField(parseTarget(formData.calorie_target), opened.calorie_target),
      protein_target_grams: clearableField(
        parseTarget(formData.protein_target_grams),
        opened.protein_target_grams,
      ),
      carbs_target_grams: clearableField(
        parseTarget(formData.carbs_target_grams),
        opened.carbs_target_grams,
      ),
      fat_target_grams: clearableField(
        parseTarget(formData.fat_target_grams),
        opened.fat_target_grams,
      ),
    }
    updateMutation.mutate({ id, data: dto }, {
      onSuccess: () => {
        setEditingId(null)
        toast('Changes saved')
      },
    })
  }

  const handleDelete = (id: string) => {
    deleteMutation.mutate(id, {
      onSuccess: () => {
        setConfirmingDeleteId(null)
        toast('Family member removed')
      },
    })
  }

  if (isLoading) {
    return <div className='p-6 text-stone-500 animate-pulse'>Loading family members...</div>
  }

  if (error) {
    return (
      <div className='p-6'>
        <div className='panel-error text-red-700 text-sm'>
          Failed to load family members: {String(error)}
        </div>
      </div>
    )
  }

  return (
    <div className='p-6'>
      <div className='flex items-center justify-between mb-6'>
        <h1 className='text-2xl font-bold text-stone-900'>Family Members</h1>
        {!isAdding && (
          <button
            onClick={() => setIsAdding(true)}
            className='btn-md btn-primary'
          >
            <IconPlus className='w-4 h-4' />
            Add Person
          </button>
        )}
      </div>

      {isAdding && (
        <div className='card p-4 mb-6 animate-slide-up'>
          <h3 className='font-semibold text-lg mb-3'>Add Family Member</h3>
          <PersonForm
            initialData={emptyForm}
            onSubmit={handleCreate}
            onCancel={() => setIsAdding(false)}
            submitLabel='Add Person'
          />
          {createMutation.error && (
            <div className='mt-2 panel-error text-red-700 text-sm'>
              {String(createMutation.error)}
            </div>
          )}
        </div>
      )}

      {people?.length === 0 && !isAdding && (
        <EmptyState
          emoji='👨‍👩‍👧‍👦'
          title='Your family awaits'
          description='Add your first family member to start planning meals together.'
          action={{ label: 'Add Person', onClick: () => setIsAdding(true) }}
        />
      )}

      <div className='grid grid-cols-1 md:grid-cols-2 gap-4'>
        {people?.map((person) => {
          const parsed = parsePerson(person)

          if (editingId === person.id) {
            return (
              <div
                key={person.id}
                className='panel-primary animate-slide-up'
              >
                <h3 className='font-semibold text-lg mb-3'>
                  Edit {person.name}
                </h3>
                <PersonForm
                  initialData={{
                    name: person.name,
                    birthdate: person.birthdate,
                    dietary_goals: person.dietary_goals || '',
                    dislikes: parsed.dislikes,
                    favorites: parsed.favorites,
                    notes: person.notes || '',
                    drink_preferences: parsed.drink_preferences,
                    drink_dislikes: parsed.drink_dislikes,
                    calorie_target: targetText(person.calorie_target),
                    protein_target_grams: targetText(person.protein_target_grams),
                    carbs_target_grams: targetText(person.carbs_target_grams),
                    fat_target_grams: targetText(person.fat_target_grams),
                  }}
                  onSubmit={(data) => handleUpdate(person, data)}
                  onCancel={() => setEditingId(null)}
                  submitLabel='Save Changes'
                />
                {updateMutation.error && (
                  <div className='mt-2 panel-error text-red-700 text-sm'>
                    {String(updateMutation.error)}
                  </div>
                )}
              </div>
            )
          }

          return (
            <div
              key={person.id}
              className='card p-4 animate-slide-up'
            >
              <div className='flex items-start justify-between'>
                <h3 className='font-semibold text-lg'>{person.name}</h3>
                <div className='flex gap-2'>
                  <button
                    onClick={() => {
                      setEditingLoaded(person)
                      setEditingId(person.id)
                    }}
                    className='text-primary-600 text-sm hover:underline'
                    aria-label={`Edit ${person.name}`}
                  >
                    <IconEdit className='w-4 h-4' />
                  </button>
                  {confirmingDeleteId === person.id
                    ? (
                      <span className='flex gap-1 items-center text-sm'>
                        <span className='text-red-600'>Delete?</span>
                        <button
                          onClick={() => handleDelete(person.id)}
                          className='text-red-700 font-semibold hover:underline'
                        >
                          Yes
                        </button>
                        <button
                          onClick={() => setConfirmingDeleteId(null)}
                          className='text-stone-500 hover:underline'
                        >
                          No
                        </button>
                      </span>
                    )
                    : (
                      <button
                        onClick={() => setConfirmingDeleteId(person.id)}
                        className='btn-sm btn-danger'
                        aria-label={`Delete ${person.name}`}
                      >
                        <IconTrash className='w-4 h-4' />
                      </button>
                    )}
                </div>
              </div>
              <p className='text-sm text-stone-500 mt-1'>
                Born: {person.birthdate}
              </p>
              {person.dietary_goals && (
                <p className='text-sm mt-1'>
                  <span className='font-medium'>Goals:</span> {person.dietary_goals}
                </p>
              )}
              {renderPrefRow('Favorites', parsed.favorites, 'mt-2')}
              {renderPrefRow('Dislikes', parsed.dislikes)}
              {renderPrefRow('Drink Prefs', parsed.drink_preferences)}
              {renderPrefRow('Drink Dislikes', parsed.drink_dislikes)}
              {targetsSummary(person) !== '' && (
                <p className='text-sm mt-1'>
                  <span className='font-medium'>Daily targets:</span>{' '}
                  <span className='text-stone-600'>{targetsSummary(person)}</span>
                </p>
              )}
              {person.notes && (
                <div className='mt-2'>
                  <RecipeMarkdown markdown={person.notes} variant='notes' />
                </div>
              )}
            </div>
          )
        })}
      </div>
    </div>
  )
}
