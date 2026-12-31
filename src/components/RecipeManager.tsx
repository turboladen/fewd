import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import {
  useCreateRecipe,
  useEnhanceInstructions,
  useImportRecipe,
  useImportRecipeFromFile,
  useImportRecipeFromUrl,
  usePreviewScaleRecipe,
  useRecipes,
  useToggleFavorite,
} from '../hooks/useRecipes'
import type {
  CreateRecipeDto,
  EnhanceResult,
  Ingredient,
  ParsedRecipe,
  PortionSize,
  ScaleResult,
  TimeValue,
} from '../types/recipe'
import {
  dropEmptyIngredients,
  formatAmount,
  formatIngredientLabel,
  formatRatio,
  formatServings,
  formatTime,
  ingredientRatio,
  ingredientsEqual,
  normalizeIngredientsPrep,
  parseRecipe,
  unnamedIngredientError,
} from '../types/recipe'
import {
  DEFAULT_RECIPE_SORT,
  isRecipeSortBy,
  RECIPE_SORT_OPTIONS,
  type RecipeSortBy,
  sortRecipes,
} from '../utils/recipeSort'
import { EmptyState } from './EmptyState'
import {
  IconArrowRight,
  IconCheck,
  IconClose,
  IconEdit,
  IconPlus,
  IconPrinter,
  IconRefresh,
  IconStar,
  IconStarFilled,
  IconTrash,
} from './Icon'
import { IngredientInput } from './IngredientInput'
import { IngredientLineText } from './IngredientLineText'
import { NumberInput } from './NumberInput'
import { RecipeMarkdown } from './RecipeMarkdown'
import { StarRating } from './StarRating'
import { TagInput } from './TagInput'
import { useToast } from './Toast'

/** localStorage key for the Recipes-tab sort preference. */
const SORT_STORAGE_KEY = 'fewd.recipes.sortBy'

// --- Sub-components ---

function TimeInput({
  label,
  value,
  onChange,
}: {
  label: string
  value: TimeValue | undefined
  onChange: (value: TimeValue | undefined) => void
}) {
  return (
    <div>
      <label className='block text-sm font-medium text-stone-700 mb-1'>
        {label}
      </label>
      <div className='flex gap-2'>
        <input
          type='number'
          min={0}
          value={value?.value ?? ''}
          onChange={(e) => {
            const v = e.target.value
            if (v === '') {
              onChange(undefined)
            } else {
              onChange({ value: parseInt(v), unit: value?.unit ?? 'minutes' })
            }
          }}
          placeholder='0'
          className='input-sm w-20'
        />
        <select
          value={value?.unit ?? 'minutes'}
          onChange={(e) => {
            if (value) {
              onChange({ ...value, unit: e.target.value as TimeValue['unit'] })
            }
          }}
          className='input-sm'
        >
          <option value='minutes'>minutes</option>
          <option value='hours'>hours</option>
          <option value='days'>days</option>
        </select>
      </div>
    </div>
  )
}

// --- Form data ---

export interface RecipeFormData {
  name: string
  description: string
  prep_time?: TimeValue
  cook_time?: TimeValue
  total_time?: TimeValue
  servings: number
  portion_size?: PortionSize
  instructions: string
  ingredients: Ingredient[]
  tags: string[]
  notes: string
  icon: string
  keeps_days?: number
  freezer_friendly?: boolean
  make_ahead_notes?: string
}

const emptyForm: RecipeFormData = {
  name: '',
  description: '',
  servings: 4,
  instructions: '',
  ingredients: [],
  tags: [],
  notes: '',
  icon: '',
}

// --- Recipe Form ---

const KEEPS_DAYS_MESSAGE = 'Enter a whole number from 0 to 365.'

/** Reads the keeps-days input: empty clears the value, and anything but a whole number from 0 to 365 is invalid. */
function parseKeepsDays(text: string): number | undefined | 'invalid' {
  if (text.trim() === '') return undefined
  const days = Number(text)
  return Number.isInteger(days) && days >= 0 && days <= 365 ? days : 'invalid'
}

export function RecipeForm({
  initialData,
  onSubmit,
  onCancel,
  submitLabel,
  rescaleBaseline,
  saving = false,
}: {
  initialData: RecipeFormData
  onSubmit: (data: RecipeFormData) => void
  onCancel: () => void
  submitLabel: string
  /** Disables submitting and Cancel, so a save in flight cannot be sent twice or abandoned. */
  saving?: boolean
  /** This holds the servings and ingredients the form opened with. When it is set, the form warns that an edited list will not be rescaled to a changed count. */
  rescaleBaseline?: { servings: number; ingredients: Ingredient[] }
}) {
  const [form, setForm] = useState<RecipeFormData>(initialData)
  const [validationError, setValidationError] = useState<string | null>(null)
  // The text typed in the keeps-days input. It is kept apart from `form.keeps_days`
  // so a value that is not a whole number stays on screen instead of being rewritten.
  const [keepsDaysText, setKeepsDaysText] = useState(String(initialData.keeps_days ?? ''))
  const keepsDaysInvalid = parseKeepsDays(keepsDaysText) === 'invalid'
  const keepsDaysInput = useRef<HTMLInputElement>(null)
  const rescaleWarning = rescaleBaseline
      && form.servings !== rescaleBaseline.servings
      && !ingredientsEqual(dropEmptyIngredients(form.ingredients), rescaleBaseline.ingredients)
    ? `You changed the ingredients, so their amounts are saved as entered and will not be rescaled to ${form.servings} ${
      form.servings === 1 ? 'serving' : 'servings'
    }. To rescale them automatically, undo your ingredient changes, save the new servings, then edit the ingredients.`
    : null

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (saving) return
    if (keepsDaysInvalid) {
      keepsDaysInput.current?.focus()
      return
    }
    const unnamed = unnamedIngredientError(form.ingredients)
    if (unnamed) {
      setValidationError(unnamed)
      return
    }
    const ingredients = dropEmptyIngredients(form.ingredients)
    if (ingredients.length === 0) {
      setValidationError('At least 1 ingredient with a name required')
      return
    }
    // `required` lets whitespace through, and the server rejects it, so
    // catch a blank name or instructions here with a message beside the form.
    if (form.name.trim() === '') {
      setValidationError('Name cannot be blank.')
      return
    }
    if (form.instructions.trim() === '') {
      setValidationError('Instructions cannot be blank. Add the steps.')
      return
    }
    setValidationError(null)
    onSubmit({ ...form, ingredients: normalizeIngredientsPrep(ingredients) })
  }

  return (
    <form onSubmit={handleSubmit} className='space-y-3'>
      <div className='grid grid-cols-1 md:grid-cols-2 gap-3'>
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
            Icon (emoji)
          </label>
          <input
            type='text'
            value={form.icon}
            onChange={(e) => setForm({ ...form, icon: e.target.value })}
            placeholder='e.g. 🍝'
            className='input w-24'
          />
        </div>
      </div>

      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Description
        </label>
        <textarea
          value={form.description}
          onChange={(e) => setForm({ ...form, description: e.target.value })}
          placeholder='Brief description of the recipe'
          className='input w-full'
          rows={2}
        />
      </div>

      <div className='grid grid-cols-2 md:grid-cols-4 gap-3'>
        <TimeInput
          label='Prep time'
          value={form.prep_time}
          onChange={(prep_time) => setForm({ ...form, prep_time })}
        />
        <TimeInput
          label='Cook time'
          value={form.cook_time}
          onChange={(cook_time) => setForm({ ...form, cook_time })}
        />
        <TimeInput
          label='Total time'
          value={form.total_time}
          onChange={(total_time) => setForm({ ...form, total_time })}
        />
        <div>
          <label className='block text-sm font-medium text-stone-700 mb-1'>
            Servings
          </label>
          <NumberInput
            value={form.servings}
            onChange={(servings) => setForm({ ...form, servings })}
            min={1}
            required
            className='input-sm w-20'
          />
        </div>
      </div>

      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Serving size <span className='text-stone-400 font-normal'>(optional)</span>
        </label>
        <div className='flex flex-wrap gap-2 items-center'>
          <input
            type='number'
            min={0}
            step='any'
            value={form.portion_size?.value ?? ''}
            onChange={(e) => {
              const v = e.target.value
              if (v === '' && !form.portion_size?.unit) {
                setForm({ ...form, portion_size: undefined })
              } else {
                setForm({
                  ...form,
                  portion_size: {
                    value: parseFloat(v) || 0,
                    unit: form.portion_size?.unit ?? '',
                  },
                })
              }
            }}
            placeholder='2'
            className='input-sm w-20'
          />
          <input
            type='text'
            value={form.portion_size?.unit ?? ''}
            onChange={(e) => {
              const unit = e.target.value
              if (!unit && !form.portion_size?.value) {
                setForm({ ...form, portion_size: undefined })
              } else {
                setForm({
                  ...form,
                  portion_size: {
                    value: form.portion_size?.value ?? 0,
                    unit,
                  },
                })
              }
            }}
            placeholder='cookies, slices, pieces...'
            className='input-sm w-full sm:w-48'
          />
          <span className='text-xs text-stone-400'>per serving</span>
        </div>
      </div>

      <IngredientInput
        label='Ingredients'
        value={form.ingredients}
        onChange={(ingredients) => setForm({ ...form, ingredients })}
      />

      <div>
        <label className='block text-sm font-medium text-stone-700 mb-1'>
          Instructions
        </label>
        <textarea
          required
          value={form.instructions}
          onChange={(e) => setForm({ ...form, instructions: e.target.value })}
          className='input w-full'
          rows={4}
          placeholder='Step-by-step instructions...'
        />
      </div>

      <TagInput
        label='Tags'
        value={form.tags}
        onChange={(tags) => setForm({ ...form, tags })}
      />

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

      <fieldset className='space-y-2'>
        <legend className='block text-sm font-medium text-stone-700 mb-1'>
          Make ahead <span className='text-stone-400 font-normal'>(optional)</span>
        </legend>
        <div className='flex flex-wrap gap-3 items-center'>
          <label htmlFor='recipe-keeps-days' className='text-sm text-stone-600'>
            Keeps (days)
          </label>
          <input
            id='recipe-keeps-days'
            ref={keepsDaysInput}
            type='number'
            min={0}
            max={365}
            step={1}
            value={keepsDaysText}
            onChange={(e) => {
              const text = e.target.value
              const days = parseKeepsDays(text)
              setKeepsDaysText(text)
              if (days !== 'invalid') setForm({ ...form, keeps_days: days })
            }}
            aria-invalid={keepsDaysInvalid || undefined}
            aria-describedby={keepsDaysInvalid ? 'recipe-keeps-days-error' : undefined}
            className='input-sm w-20'
          />
          {keepsDaysInvalid && (
            <span id='recipe-keeps-days-error' role='alert' className='text-sm text-red-700'>
              {KEEPS_DAYS_MESSAGE}
            </span>
          )}
          <label htmlFor='recipe-freezer' className='text-sm text-stone-600'>Freezer</label>
          <select
            id='recipe-freezer'
            value={form.freezer_friendly === undefined ? '' : form.freezer_friendly ? 'yes' : 'no'}
            onChange={(e) =>
              setForm({
                ...form,
                freezer_friendly: e.target.value === '' ? undefined : e.target.value === 'yes',
              })}
            className='input-sm'
          >
            <option value=''>Not stated</option>
            <option value='yes'>Freezes well</option>
            <option value='no'>Does not freeze well</option>
          </select>
        </div>
        <label htmlFor='recipe-make-ahead-notes' className='block text-sm text-stone-600'>
          Make-ahead notes
        </label>
        <textarea
          id='recipe-make-ahead-notes'
          value={form.make_ahead_notes ?? ''}
          onChange={(e) => setForm({ ...form, make_ahead_notes: e.target.value })}
          className='input w-full'
          rows={2}
        />
      </fieldset>

      {validationError && (
        <div role='alert' className='panel-error text-red-700 text-sm'>
          {validationError}
        </div>
      )}

      {/* The live region stays mounted so screen readers announce the text when it appears. While empty it takes no spacing. */}
      <div
        role='status'
        className={rescaleWarning ? 'panel-warning text-amber-800 text-sm' : 'empty:mb-0'}
      >
        {rescaleWarning}
      </div>

      <div className='flex gap-2'>
        <button
          type='submit'
          disabled={saving}
          className='btn-md btn-primary'
        >
          {submitLabel}
        </button>
        <button
          type='button'
          onClick={onCancel}
          disabled={saving}
          className='btn-md btn-outline'
        >
          Cancel
        </button>
      </div>
    </form>
  )
}

// --- Import Form ---

/**
 * Recursive sub-row for the scaling preview's `or_alternative` chain.
 * The scaling preview keeps a column-aligned [amount w-16][unit w-12][label]
 * grid for the primary ingredient (the amount column is editable wherever
 * the amount is a single value); each chained alt renders one matching row
 * underneath in italic muted text. Walks `or_alternative` recursively so
 * "milk or cream or water" surfaces all three levels — without this the
 * deeper alts would be hidden before the user saves the scaled recipe.
 *
 * Exported only for unit-testing the chained-alt rendering path; the
 * scaling-preview's parent component is the only production consumer.
 */
export function ScalingPreviewAltRow({ ingredient }: { ingredient: Ingredient }) {
  return (
    <>
      <div className='flex gap-2 items-center text-sm text-stone-500 italic p-1'>
        <span className='w-16 text-right'>{formatAmount(ingredient.amount)}</span>
        <span className='w-12'>{ingredient.unit}</span>
        <span>or {formatIngredientLabel(ingredient)}</span>
      </div>
      {ingredient.or_alternative && <ScalingPreviewAltRow ingredient={ingredient.or_alternative} />}
    </>
  )
}

function ImportRecipeForm({
  onSubmitMarkdown,
  onSubmitUrl,
  onSubmitFile,
  onCancel,
  markdownError,
  urlError,
  fileError,
  urlLoading,
  urlLoadingMessage,
  fileLoading,
  markdownLoading,
}: {
  onSubmitMarkdown: (markdown: string) => void
  onSubmitUrl: (url: string) => void
  onSubmitFile: (file: File) => void
  onCancel: () => void
  markdownError?: string
  urlError?: string
  fileError?: string
  urlLoading?: boolean
  urlLoadingMessage?: string
  fileLoading?: boolean
  markdownLoading?: boolean
}) {
  const [importMode, setImportMode] = useState<'markdown' | 'url' | 'pdf'>('url')
  const [markdown, setMarkdown] = useState('')
  const [url, setUrl] = useState('')
  const [selectedFile, setSelectedFile] = useState<File | null>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)

  const handleMarkdownSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (markdownLoading) return
    onSubmitMarkdown(markdown)
  }

  const handleUrlSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    onSubmitUrl(url)
  }

  const handleChooseFile = () => {
    fileInputRef.current?.click()
  }

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    if (file) {
      setSelectedFile(file)
    }
  }

  const handleFileSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (selectedFile) {
      onSubmitFile(selectedFile)
    }
  }

  const tabs: { key: typeof importMode; label: string }[] = [
    { key: 'url', label: 'From URL' },
    { key: 'pdf', label: 'From PDF' },
    { key: 'markdown', label: 'Paste Markdown' },
  ]

  return (
    <div className='space-y-3'>
      <div className='flex gap-1 border-b border-stone-200'>
        {tabs.map((tab) => (
          <button
            key={tab.key}
            onClick={() => setImportMode(tab.key)}
            className={`px-3 py-2 text-sm font-medium border-b-2 -mb-px ${
              importMode === tab.key
                ? 'border-primary-600 text-primary-600'
                : 'border-transparent text-stone-500 hover:text-stone-700'
            }`}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {importMode === 'markdown' && (
        <form onSubmit={handleMarkdownSubmit} className='space-y-3'>
          <div>
            <label className='block text-sm font-medium text-stone-700 mb-1'>
              Paste recipe markdown
            </label>
            <textarea
              required
              value={markdown}
              onChange={(e) => setMarkdown(e.target.value)}
              className='input w-full font-mono'
              rows={12}
              placeholder={`# Recipe Name\nDescription here\nPrep time: 15 min\nServings: 4\n\n## Ingredients\n- 2 cups flour\n- 1 tsp salt\n\n## Instructions\n1. Mix ingredients...\n\n## Tags\ndinner, quick`}
            />
          </div>
          {markdownError && (
            <div className='panel-error text-red-700 text-sm'>
              {markdownError}
            </div>
          )}
          <div className='flex gap-2'>
            <button
              type='submit'
              disabled={markdownLoading}
              className='btn-md btn-primary disabled:cursor-wait'
            >
              Import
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
      )}

      {importMode === 'url' && (
        <form onSubmit={handleUrlSubmit} className='space-y-3'>
          <div>
            <label className='block text-sm font-medium text-stone-700 mb-1'>
              Recipe URL
            </label>
            <input
              type='url'
              required
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder='https://example.com/recipe/...'
              className='input w-full'
            />
            <p className='text-xs text-stone-500 mt-1'>
              Paste a link to a recipe page. AI will extract the recipe automatically.
            </p>
          </div>
          {urlError && (
            <div className='panel-error text-red-700 text-sm'>
              {urlError}
            </div>
          )}
          <div className='flex gap-2'>
            <button
              type='submit'
              disabled={urlLoading}
              className='btn-md btn-primary disabled:cursor-wait'
            >
              {urlLoading ? (urlLoadingMessage || 'Analyzing recipe...') : 'Import'}
            </button>
            <button
              type='button'
              onClick={onCancel}
              disabled={urlLoading}
              className='btn-md btn-outline'
            >
              Cancel
            </button>
          </div>
        </form>
      )}

      {importMode === 'pdf' && (
        <form onSubmit={handleFileSubmit} className='space-y-3'>
          <div>
            <label className='block text-sm font-medium text-stone-700 mb-1'>
              PDF File
            </label>
            <div className='flex gap-2 items-center'>
              <input
                ref={fileInputRef}
                type='file'
                accept='.pdf'
                onChange={handleFileChange}
                className='hidden'
              />
              <button
                type='button'
                onClick={handleChooseFile}
                className='btn-sm btn-outline'
              >
                Choose File
              </button>
              <span className='text-sm text-stone-600'>
                {selectedFile ? selectedFile.name : 'No file selected'}
              </span>
            </div>
            <p className='text-xs text-stone-500 mt-1'>
              Select a PDF with recipe text. AI will extract the recipe automatically.
            </p>
          </div>
          {fileError && (
            <div className='panel-error text-red-700 text-sm'>
              {fileError}
            </div>
          )}
          <div className='flex gap-2'>
            <button
              type='submit'
              disabled={!selectedFile || fileLoading}
              className='btn-md btn-primary disabled:cursor-wait'
            >
              {fileLoading ? 'Analyzing recipe...' : 'Import'}
            </button>
            <button
              type='button'
              onClick={onCancel}
              disabled={fileLoading}
              className='btn-md btn-outline'
            >
              Cancel
            </button>
          </div>
        </form>
      )}
    </div>
  )
}

// --- Scale Recipe Panel ---

/**
 * Formats a flag's pre-rounding value for the "Rounded from" hint, with up to
 * three decimals and trailing zeros trimmed (1.495, 3.75). Up to six decimals
 * are used instead whenever the three-decimal value would not round to the
 * amount shown beside it.
 */
function formatRoundedFrom(scaledValue: number, roundedValue: number): string {
  // Without the fallback, 0.9999 would read as 1, 1.49985 as 1.5 (which rounds
  // to 2), and a clamped 0.0004 as 0.
  const short = Number(scaledValue.toFixed(3))
  // Positive amounts round half away from zero, which Math.round matches, and
  // any positive amount below one half is clamped up to 1.
  const clampedToOne = roundedValue === 1 && short > 0 && short < 0.5
  const consistent = short !== roundedValue
    && (Math.round(short) === roundedValue || clampedToOne)
  return String(consistent ? short : Number(scaledValue.toFixed(6)))
}

export function ScaleRecipePanel({
  parsed,
  onSaveAsNew,
  onUpdateInPlace,
  onCancel,
  error,
  saving = false,
}: {
  parsed: ParsedRecipe
  onSaveAsNew: (ingredients: Ingredient[], servings: number) => void
  onUpdateInPlace: (ingredients: Ingredient[], servings: number) => void
  onCancel: () => void
  error?: string
  /** Disables the save and Cancel buttons, so a save in flight cannot be sent twice or abandoned. */
  saving?: boolean
}) {
  const [targetServings, setTargetServings] = useState(parsed.servings)
  // `servings` is what the previewed amounts were scaled for, and `edited`
  // holds the user's changes to them. Saving is allowed only while the
  // servings box still matches `servings`.
  const [preview, setPreview] = useState<
    (ScaleResult & { servings: number; edited: Ingredient[] }) | null
  >(null)
  const previewMutation = usePreviewScaleRecipe()
  const staleHintId = useId()

  const canPreview = targetServings >= 1 && targetServings !== parsed.servings

  const handlePreview = () => {
    if (!canPreview) return
    // The current preview and its edits stay until a new preview succeeds, and
    // saving follows the servings box meanwhile, as it does at any other time.
    previewMutation.mutate(
      { id: parsed.id, newServings: targetServings },
      {
        // TanStack Query runs these callbacks only for the latest mutate call,
        // so a slower, earlier preview cannot overwrite a later one.
        onSuccess: (result, variables) => {
          setPreview({ ...result, servings: variables.newServings, edited: result.ingredients })
        },
      },
    )
  }

  const previewIsStale = preview?.servings !== targetServings
  const canSave = !previewIsStale && !saving

  const flagsByIndex = new Map(preview?.flagged.map((f) => [f.index, f]) ?? [])

  const handleIngredientChange = (index: number, updated: Ingredient) => {
    if (!preview) return
    const edited = [...preview.edited]
    edited[index] = updated
    setPreview({ ...preview, edited })
  }

  return (
    <div className='panel-secondary animate-slide-up'>
      <h3 className='font-semibold text-lg mb-3'>Scale: {parsed.name}</h3>

      <div className='flex items-center gap-3 mb-4'>
        <span className='text-sm text-stone-600'>
          Current: {parsed.servings} serving{parsed.servings !== 1 ? 's' : ''}
        </span>
        <span className='text-stone-400'>
          <IconArrowRight className='w-4 h-4' />
        </span>
        <NumberInput
          value={targetServings}
          onChange={setTargetServings}
          min={1}
          className='input-sm w-20'
        />
        <span className='text-sm text-stone-600'>servings</span>
        <button
          onClick={handlePreview}
          disabled={!canPreview}
          className='btn-sm btn-secondary'
        >
          Preview
        </button>
      </div>

      {/* A preview failure matters only while the box holds the servings that failed. */}
      {previewMutation.error && previewMutation.variables?.newServings === targetServings && (
        <div className='mb-3 panel-error text-red-700 text-sm'>
          {previewMutation.error instanceof Error
            ? previewMutation.error.message
            : 'Could not preview scale. Try again or refresh.'}
        </div>
      )}

      {preview && (
        <>
          {preview.flagged.length > 0 && (
            <div className='mb-3 panel-warning text-amber-800 text-sm'>
              Some ingredients were rounded to whole amounts. Adjust them below if needed.
            </div>
          )}

          <div className='space-y-1 mb-4'>
            <div className='grid grid-cols-[6rem_minmax(6rem,8rem)_3rem_1fr_4rem] gap-2 items-center text-xs text-stone-500 px-1'>
              <span className='text-right'>Original</span>
              <span>Current</span>
              <span className='sr-only'>Unit</span>
              <span className='sr-only'>Ingredient</span>
              <span className='text-right'>Ratio</span>
            </div>
            {preview.edited.map((ing, i) => {
              const original = parsed.ingredients[i]
              const ratio = original
                ? ingredientRatio(ing.amount, original.amount)
                : null
              const flag = flagsByIndex.get(i)
              const isFlagged = flag !== undefined
              const previewed = preview.ingredients[i]?.amount
              // A flag carries only a range's min, so a range row, including one
              // that collapsed to a single amount, gets no hint. The hint also
              // hides once the user overrides the rounded value.
              const roundedFrom = flag !== undefined
                  && parsed.ingredients[i]?.amount.type === 'single'
                  && previewed?.type === 'single'
                  && ing.amount.type === 'single'
                  && ing.amount.value === previewed.value
                ? formatRoundedFrom(flag.scaled_value, previewed.value)
                : null
              return (
                <div key={i}>
                  <div className='grid grid-cols-[6rem_minmax(6rem,8rem)_3rem_1fr_4rem] gap-2 items-center text-sm p-1'>
                    <span className='font-medium text-right text-stone-600'>
                      {original ? formatAmount(original.amount) : '—'}
                    </span>
                    {ing.amount.type === 'range'
                      ? (
                        // Range amounts (e.g. "1-2 cups") aren't editable in
                        // place — committing as a single value would silently
                        // drop the max bound.
                        <span
                          className={`font-medium tabular-nums ${
                            isFlagged ? 'rounded border border-amber-300 px-1' : ''
                          }`}
                        >
                          {formatAmount(ing.amount)}
                        </span>
                      )
                      : (
                        <NumberInput
                          value={ing.amount.value}
                          onChange={(val) =>
                            handleIngredientChange(i, {
                              ...ing,
                              amount: { type: 'single', value: val },
                            })}
                          min={0}
                          step='any'
                          className={`input-sm ${isFlagged ? 'border-amber-300' : ''}`}
                          aria-label={`${ing.name} amount`}
                        />
                      )}
                    <span className='text-stone-500'>{ing.unit}</span>
                    <span>{formatIngredientLabel(ing)}</span>
                    <span className='text-right text-stone-500 tabular-nums'>
                      {formatRatio(ratio)}
                    </span>
                  </div>
                  {roundedFrom !== null && (
                    <p className='text-xs text-amber-700 ml-[6.75rem]'>
                      Rounded from {roundedFrom}
                    </p>
                  )}
                  {ing.or_alternative && <ScalingPreviewAltRow ingredient={ing.or_alternative} />}
                </div>
              )
            })}
          </div>

          {error && (
            <div className='mb-3 panel-error text-red-700 text-sm'>
              {error}
            </div>
          )}

          {previewIsStale && (
            <p id={staleHintId} className='mb-3 text-sm text-stone-600'>
              This preview is for {preview.servings}{' '}
              {preview.servings === 1 ? 'serving' : 'servings'}. Set servings back to{' '}
              {preview.servings}
              {canPreview ? ', or preview again,' : ''} to save.
            </p>
          )}
        </>
      )}

      <div className='flex gap-2'>
        {preview && (
          <>
            <button
              onClick={() => onSaveAsNew(preview.edited, preview.servings)}
              disabled={!canSave}
              aria-describedby={previewIsStale ? staleHintId : undefined}
              className='btn-sm btn-primary'
            >
              Save as New Recipe
            </button>
            <button
              onClick={() => onUpdateInPlace(preview.edited, preview.servings)}
              disabled={!canSave}
              aria-describedby={previewIsStale ? staleHintId : undefined}
              className='btn-sm btn-outline'
            >
              Update This Recipe
            </button>
          </>
        )}
        <button
          onClick={onCancel}
          disabled={saving}
          className='btn-sm btn-outline'
        >
          Cancel
        </button>
      </div>
    </div>
  )
}

// --- Recipe Detail View ---

export function RecipeDetail({
  parsed,
  parentName,
  onEdit,
  onScale,
  onAdapt,
  onCook,
  onDelete,
  onToggleFavorite,
  onRatingChange,
  onRatingClear,
  onClose,
  confirmingDelete,
  onConfirmDelete,
  onCancelDelete,
}: {
  parsed: ParsedRecipe
  parentName: string | null
  onEdit: () => void
  onScale: () => void
  onAdapt: () => void
  onCook: () => void
  onDelete: () => void
  onToggleFavorite: () => void
  onRatingChange: (rating: number) => void
  onRatingClear?: () => void
  onClose: () => void
  confirmingDelete: boolean
  onConfirmDelete: () => void
  onCancelDelete: () => void
}) {
  const [enhancedMode, setEnhancedMode] = useState(false)
  // The whole result is cached, a zero count included, so toggling again never refetches.
  const [enhanceResult, setEnhanceResult] = useState<EnhanceResult | null>(null)
  const enhanceMutation = useEnhanceInstructions()
  const nothingToAdd = enhanceResult?.injection_count === 0
  const makeAhead = makeAheadSummary(parsed)

  const handleToggleEnhanced = () => {
    if (enhancedMode) {
      setEnhancedMode(false)
      return
    }
    if (enhanceResult) {
      setEnhancedMode(enhanceResult.injection_count > 0)
      return
    }
    enhanceMutation.mutate(parsed.id, {
      onSuccess: (result) => {
        setEnhanceResult(result)
        setEnhancedMode(result.injection_count > 0)
      },
    })
  }

  return (
    <div className='card p-6 md:col-span-2 animate-fade-in print-recipe'>
      {/* Header */}
      <div className='flex flex-col sm:flex-row items-start sm:justify-between gap-2 mb-4'>
        <div>
          <div className='flex items-center gap-2'>
            {parsed.icon && <span className='text-2xl'>{parsed.icon}</span>}
            <h2 className='text-xl font-semibold'>{parsed.name}</h2>
            <button
              onClick={onToggleFavorite}
              className={`text-xl print:hidden ${
                parsed.is_favorite ? 'text-accent-500' : 'text-stone-300 hover:text-accent-400'
              }`}
              aria-label={parsed.is_favorite ? 'Remove from favorites' : 'Add to favorites'}
            >
              {parsed.is_favorite
                ? <IconStarFilled className='w-5 h-5' />
                : <IconStar className='w-5 h-5' />}
            </button>
          </div>
          <div className='flex items-center gap-2 mt-1 print:hidden'>
            <StarRating
              value={parsed.rating}
              onChange={onRatingChange}
              onClear={onRatingClear}
              size='md'
            />
          </div>
          {parsed.description && <p className='text-stone-600 mt-1'>{parsed.description}</p>}
        </div>
        <div className='flex flex-wrap gap-1.5 items-center print:hidden'>
          <button onClick={onCook} className='btn-sm btn-primary'>
            Cook this
          </button>
          <button onClick={() => window.print()} className='btn-xs btn-outline'>
            <IconPrinter className='w-3.5 h-3.5' />
            Print
          </button>
          <span className='text-stone-200 mx-0.5' aria-hidden='true'>|</span>
          <button onClick={onEdit} className='btn-xs btn-outline'>
            <IconEdit className='w-3.5 h-3.5' />
            Edit
          </button>
          <button onClick={onScale} className='btn-xs btn-outline'>
            Scale
          </button>
          <button onClick={onAdapt} className='btn-xs btn-outline'>
            <IconRefresh className='w-3.5 h-3.5' />
            Adapt
          </button>
          <span className='text-stone-200 mx-0.5' aria-hidden='true'>|</span>
          {confirmingDelete
            ? (
              <span className='flex gap-1 items-center'>
                <span className='text-red-600 text-xs'>Delete?</span>
                <button onClick={onConfirmDelete} className='btn-xs btn-danger-solid'>
                  Yes
                </button>
                <button onClick={onCancelDelete} className='btn-xs btn-outline'>
                  No
                </button>
              </span>
            )
            : (
              <button
                onClick={onDelete}
                className='btn-xs border border-red-200 text-red-600 hover:bg-red-50 hover:border-red-300'
              >
                <IconTrash className='w-3.5 h-3.5' />
                Delete
              </button>
            )}
          <button
            onClick={onClose}
            className='ml-auto p-1 text-stone-400 hover:text-stone-600 hover:bg-stone-100 rounded-sm'
            title='Back to list'
          >
            <IconClose className='w-5 h-5' />
          </button>
        </div>
      </div>

      {/* Parent recipe link */}
      {parentName && (
        <div className='text-sm text-stone-500 mb-2'>
          {parsed.source === 'ai_adapted' ? 'Adapted from' : 'Scaled from'}:{' '}
          <span
            className={`font-medium ${
              parsed.source === 'ai_adapted' ? 'text-secondary-600' : 'text-secondary-600'
            }`}
          >
            {parentName}
          </span>
        </div>
      )}

      {/* Source URL */}
      {parsed.source_url && (
        <div className='text-sm text-stone-500 mb-2'>
          Source:{' '}
          <a
            href={parsed.source_url}
            target='_blank'
            rel='noopener noreferrer'
            className='text-primary-600 hover:text-primary-700 underline'
          >
            {(() => {
              try {
                return new URL(parsed.source_url).hostname.replace(/^www\./, '')
              } catch {
                return parsed.source_url
              }
            })()}
          </a>
        </div>
      )}

      {/* Meta row */}
      <div className='flex flex-wrap gap-4 text-sm text-stone-500 mb-4 pb-4 border-b border-stone-100'>
        <span>Servings: {formatServings(parsed.servings, parsed.portion_size)}</span>
        {parsed.prep_time && <span>Prep: {formatTime(parsed.prep_time)}</span>}
        {parsed.cook_time && <span>Cook: {formatTime(parsed.cook_time)}</span>}
        {parsed.total_time && <span>Total: {formatTime(parsed.total_time)}</span>}
        {parsed.times_planned > 0 && (
          <span>Planned {parsed.times_planned} time{parsed.times_planned !== 1 ? 's' : ''}</span>
        )}
      </div>

      <div className='grid grid-cols-1 md:grid-cols-3 gap-6'>
        {/* Ingredients */}
        <div>
          <h3 className='font-semibold mb-2'>Ingredients</h3>
          {parsed.ingredients.length > 0
            ? (
              <ul className='space-y-1'>
                {parsed.ingredients.map((ing, i) => (
                  <li key={i} className='text-sm'>
                    <IngredientLineText ingredient={ing} />
                  </li>
                ))}
              </ul>
            )
            : <p className='text-sm text-stone-400'>No ingredients listed</p>}
        </div>

        {/* Instructions */}
        <div className='md:col-span-2'>
          <div className='flex items-center gap-2 mb-2'>
            <h3 className='font-semibold'>Instructions</h3>
            {parsed.instructions && (
              <button
                onClick={handleToggleEnhanced}
                disabled={enhanceMutation.isPending}
                className={`text-xs px-2 py-0.5 rounded border print:hidden ${
                  enhancedMode
                    ? 'bg-primary-100 border-primary-300 text-primary-700'
                    : 'bg-stone-50 border-stone-200 text-stone-600 hover:bg-stone-100'
                } ${enhanceMutation.isPending ? 'opacity-50 cursor-wait' : ''}`}
              >
                {enhanceMutation.isPending
                  ? 'Loading...'
                  : enhancedMode
                  ? (
                    <>
                      Enhanced <IconCheck className='w-3 h-3 inline' />
                    </>
                  )
                  : 'Enhanced view'}
              </button>
            )}
            {nothingToAdd && (
              <span className='text-xs text-stone-500 print:hidden'>No amounts to add</span>
            )}
          </div>
          {parsed.instructions
            ? (
              <RecipeMarkdown
                markdown={enhancedMode && enhanceResult
                  ? enhanceResult.enhanced_text
                  : parsed.instructions}
                variant='detail'
              />
            )
            : <p className='text-sm text-stone-400'>No instructions</p>}
          {enhanceMutation.error && (
            <p className='text-sm text-red-600 mt-1'>
              {String(enhanceMutation.error)}
            </p>
          )}
        </div>
      </div>

      {/* Nutrition */}
      {parsed.nutrition_per_serving && (
        <div className='mt-4 pt-4 border-t border-stone-100'>
          <h3 className='font-semibold mb-2'>Nutrition (per serving)</h3>
          <div className='flex gap-4 text-sm'>
            {parsed.nutrition_per_serving.calories != null && (
              <span>{parsed.nutrition_per_serving.calories} cal</span>
            )}
            {parsed.nutrition_per_serving.protein_grams != null && (
              <span>{parsed.nutrition_per_serving.protein_grams}g protein</span>
            )}
            {parsed.nutrition_per_serving.carbs_grams != null && (
              <span>{parsed.nutrition_per_serving.carbs_grams}g carbs</span>
            )}
            {parsed.nutrition_per_serving.fat_grams != null && (
              <span>{parsed.nutrition_per_serving.fat_grams}g fat</span>
            )}
          </div>
          {parsed.nutrition_per_serving.notes && (
            <p className='mt-1 text-xs text-stone-500'>{parsed.nutrition_per_serving.notes}</p>
          )}
        </div>
      )}

      {(makeAhead || parsed.make_ahead_notes) && (
        <div className='mb-4 text-sm text-stone-600'>
          {makeAhead && <p>{makeAhead}</p>}
          {parsed.make_ahead_notes && <p className='mt-1'>{parsed.make_ahead_notes}</p>}
        </div>
      )}

      {/* Tags */}
      {parsed.tags.length > 0 && (
        <div className='flex flex-wrap gap-1 mt-4 pt-4 border-t border-stone-100'>
          {parsed.tags.map((tag, i) => (
            <span
              key={i}
              className='tag'
            >
              {tag}
            </span>
          ))}
        </div>
      )}

      {/* Notes */}
      {parsed.notes && (
        <div className='mt-4 pt-4 border-t border-stone-100'>
          <h3 className='font-semibold mb-1'>Notes</h3>
          <RecipeMarkdown markdown={parsed.notes} variant='notes' />
        </div>
      )}
    </div>
  )
}

// "Keeps 4 days · freezes well", or null when the recipe records neither fact.
function makeAheadSummary(
  recipe: { keeps_days: number | null; freezer_friendly: boolean | null },
): string | null {
  const parts: string[] = []
  if (recipe.keeps_days !== null) {
    parts.push(
      recipe.keeps_days === 0
        ? 'Best the day it is made'
        : `Keeps ${recipe.keeps_days} ${recipe.keeps_days === 1 ? 'day' : 'days'}`,
    )
  }
  if (recipe.freezer_friendly !== null) {
    parts.push(recipe.freezer_friendly ? 'freezes well' : 'does not freeze well')
  }
  return parts.length > 0 ? parts.join(' · ') : null
}

// --- Main Component ---

export function RecipeManager() {
  const queryClient = useQueryClient()
  const navigate = useNavigate()
  const { toast } = useToast()
  const { data: recipes, isLoading, error } = useRecipes()
  const createMutation = useCreateRecipe()
  const toggleFavoriteMutation = useToggleFavorite()
  const importMutation = useImportRecipe()
  const importUrlMutation = useImportRecipeFromUrl()
  const importFileMutation = useImportRecipeFromFile()

  const [searchQuery, setSearchQuery] = useState('')
  const [viewMode, setViewMode] = useState<'list' | 'add' | 'import'>('list')
  const [sortBy, setSortBy] = useState<RecipeSortBy>(() => {
    // localStorage access throws (SecurityError) when site storage is blocked —
    // e.g. Safari "Block All Cookies". Reading it during render would otherwise
    // crash the whole app via the root ErrorBoundary, so fall back silently.
    try {
      const saved = localStorage.getItem(SORT_STORAGE_KEY)
      return isRecipeSortBy(saved) ? saved : DEFAULT_RECIPE_SORT
    } catch {
      return DEFAULT_RECIPE_SORT
    }
  })

  useEffect(() => {
    // Persistence is best-effort; ignore storage-denied / quota errors.
    try {
      localStorage.setItem(SORT_STORAGE_KEY, sortBy)
    } catch {
      // no-op
    }
  }, [sortBy])

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // The add form disables Cancel while its save is in flight, and Escape
      // must not abandon that save either.
      if (e.key === 'Escape' && viewMode !== 'list' && !createMutation.isPending) {
        setViewMode('list')
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [viewMode, createMutation.isPending])

  const filteredRecipes = useMemo(() => {
    if (!recipes) return undefined
    const matched = recipes.filter((r) => r.name.toLowerCase().includes(searchQuery.toLowerCase()))
    return sortRecipes(matched, sortBy)
  }, [recipes, searchQuery, sortBy])

  const handleCreate = (formData: RecipeFormData) => {
    const dto: CreateRecipeDto = {
      name: formData.name,
      source: 'manual',
      servings: formData.servings,
      portion_size: formData.portion_size,
      instructions: formData.instructions,
      ingredients: formData.ingredients,
      tags: formData.tags,
      description: formData.description || undefined,
      prep_time: formData.prep_time,
      cook_time: formData.cook_time,
      total_time: formData.total_time,
      notes: formData.notes || undefined,
      icon: formData.icon || undefined,
      keeps_days: formData.keeps_days,
      freezer_friendly: formData.freezer_friendly,
      make_ahead_notes: formData.make_ahead_notes?.trim() || undefined,
    }
    createMutation.mutate(dto, {
      onSuccess: (recipe) => {
        toast('Recipe created')
        setViewMode('list')
        navigate(`/recipes/${recipe.slug}`)
      },
    })
  }

  const handleImport = (markdown: string) => {
    importMutation.mutate({ markdown }, {
      onSuccess: (recipe) => {
        toast('Recipe imported')
        setViewMode('list')
        navigate(`/recipes/${recipe.slug}`)
      },
    })
  }

  const handleImportFromUrl = (url: string) => {
    importUrlMutation.mutate({ url }, {
      onSuccess: (recipe) => {
        queryClient.invalidateQueries({ queryKey: ['recipes'] })
        toast('Recipe imported from URL')
        setViewMode('list')
        navigate(`/recipes/${recipe.slug}`)
      },
    })
  }

  const handleImportFromFile = (file: File) => {
    importFileMutation.mutate(file, {
      onSuccess: (recipe) => {
        toast('Recipe imported from PDF')
        setViewMode('list')
        navigate(`/recipes/${recipe.slug}`)
      },
    })
  }

  if (isLoading) {
    return <div className='p-6 text-stone-500 animate-pulse'>Loading recipes...</div>
  }

  if (error) {
    return (
      <div className='p-6'>
        <div className='panel-error text-red-700 text-sm'>
          Failed to load recipes: {String(error)}
        </div>
      </div>
    )
  }

  return (
    <div className='p-6'>
      <div className='flex items-center justify-between mb-6'>
        <h1 className='text-2xl font-bold text-stone-900'>Recipes</h1>
        {viewMode === 'list' && (
          <div className='flex gap-2'>
            <button
              onClick={() => setViewMode('add')}
              className='btn-md btn-primary'
            >
              <IconPlus className='w-4 h-4' /> Add Recipe
            </button>
            <button
              onClick={() => setViewMode('import')}
              className='btn-md btn-outline'
            >
              Import
            </button>
          </div>
        )}
      </div>

      {viewMode === 'add' && (
        <div className='mb-6 card p-4 animate-slide-up'>
          <h3 className='font-semibold text-lg mb-3'>Add Recipe</h3>
          <RecipeForm
            initialData={emptyForm}
            onSubmit={handleCreate}
            onCancel={() => setViewMode('list')}
            submitLabel='Add Recipe'
            saving={createMutation.isPending}
          />
          {createMutation.error && (
            <div className='mt-2 panel-error text-red-700 text-sm'>
              {String(createMutation.error)}
            </div>
          )}
        </div>
      )}

      {viewMode === 'import' && (
        <div className='mb-6 card p-4 animate-slide-up'>
          <h3 className='font-semibold text-lg mb-3'>Import Recipe</h3>
          <ImportRecipeForm
            onSubmitMarkdown={handleImport}
            onSubmitUrl={handleImportFromUrl}
            onSubmitFile={handleImportFromFile}
            onCancel={() => setViewMode('list')}
            markdownError={importMutation.error ? String(importMutation.error) : undefined}
            urlError={importUrlMutation.error ? String(importUrlMutation.error) : undefined}
            fileError={importFileMutation.error ? String(importFileMutation.error) : undefined}
            urlLoading={importUrlMutation.isPending}
            urlLoadingMessage={importUrlMutation.progress?.message}
            fileLoading={importFileMutation.isPending}
            markdownLoading={importMutation.isPending}
          />
        </div>
      )}

      {viewMode === 'list' && (
        <div className='mb-4 flex flex-wrap items-center gap-2'>
          <input
            type='text'
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder='Search recipes...'
            className='input w-full md:w-64'
          />
          <select
            aria-label='Sort recipes'
            value={sortBy}
            onChange={(e) =>
              setSortBy(isRecipeSortBy(e.target.value) ? e.target.value : DEFAULT_RECIPE_SORT)}
            className='input w-full md:w-56'
          >
            {RECIPE_SORT_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </div>
      )}

      {filteredRecipes?.length === 0 && viewMode === 'list' && (
        searchQuery
          ? <p className='text-stone-500'>No recipes match your search.</p>
          : (
            <EmptyState
              emoji='📖'
              title='Your recipe book is empty'
              description='Add a recipe manually or import one to get started.'
              action={{ label: 'Add Recipe', onClick: () => setViewMode('add') }}
            />
          )
      )}

      <div className='grid grid-cols-1 md:grid-cols-2 gap-4'>
        {filteredRecipes?.map((recipe) => {
          const parsed = parseRecipe(recipe)

          return (
            <div
              key={recipe.id}
              className='card-hover p-4 animate-slide-up'
            >
              <div className='flex items-start justify-between'>
                <div className='flex items-center gap-2'>
                  {recipe.icon && <span className='text-xl'>{recipe.icon}</span>}
                  <button
                    onClick={() => navigate(`/recipes/${recipe.slug}`)}
                    className='font-semibold text-lg hover:text-primary-600 text-left'
                  >
                    {recipe.name}
                  </button>
                  <button
                    onClick={() => toggleFavoriteMutation.mutate(recipe.id)}
                    className={`text-lg ${
                      recipe.is_favorite
                        ? 'text-accent-500'
                        : 'text-stone-300 hover:text-accent-400'
                    }`}
                    title={recipe.is_favorite ? 'Unfavorite' : 'Favorite'}
                  >
                    {recipe.is_favorite
                      ? <IconStarFilled className='w-5 h-5' />
                      : <IconStar className='w-5 h-5' />}
                  </button>
                  <StarRating value={recipe.rating} size='sm' />
                </div>
              </div>

              {recipe.description && (
                <p className='text-sm text-stone-600 mt-1'>{recipe.description}</p>
              )}

              <div className='flex gap-4 mt-2 text-sm text-stone-500'>
                <span>Servings: {formatServings(recipe.servings, parsed.portion_size)}</span>
                {parsed.prep_time && <span>Prep: {formatTime(parsed.prep_time)}</span>}
                {parsed.cook_time && <span>Cook: {formatTime(parsed.cook_time)}</span>}
                {parsed.total_time && <span>Total: {formatTime(parsed.total_time)}</span>}
              </div>

              {parsed.tags.length > 0 && (
                <div className='flex flex-wrap gap-1 mt-2'>
                  {parsed.tags.map((tag, i) => (
                    <span
                      key={i}
                      className='tag'
                    >
                      {tag}
                    </span>
                  ))}
                </div>
              )}

              {recipe.times_planned > 0 && (
                <p className='text-xs text-stone-400 mt-2'>
                  Planned {recipe.times_planned} time{recipe.times_planned !== 1 ? 's' : ''}
                </p>
              )}
            </div>
          )
        })}
      </div>
    </div>
  )
}
