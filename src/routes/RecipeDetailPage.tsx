import { useCallback, useEffect, useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { AdaptRecipePanel } from '../components/AdaptRecipePanel'
import { CookingView } from '../components/CookingView'
import { EmptyState } from '../components/EmptyState'
import { IconArrowLeft } from '../components/Icon'
import {
  RecipeDetail,
  RecipeForm,
  type RecipeFormData,
  ScaleRecipePanel,
} from '../components/RecipeManager'
import { useToast } from '../components/Toast'
import {
  useCreateRecipe,
  useDeleteRecipe,
  useEnhancedInstructions,
  useRecipe,
  useToggleFavorite,
  useUpdateRecipe,
} from '../hooks/useRecipes'
import type { CreateRecipeDto, Ingredient, Recipe, UpdateRecipeDto } from '../types/recipe'
import { ingredientsEqual, parseRecipe } from '../types/recipe'
import { clearableField } from '../utils/clearableField'

type Mode = 'view' | 'edit' | 'scale' | 'adapt' | 'adapt-edit'

export function RecipeDetailPage() {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const [searchParams, setSearchParams] = useSearchParams()
  const { toast } = useToast()
  const { data: recipe, isLoading, error } = useRecipe(id ?? '')
  const createMutation = useCreateRecipe()
  const updateMutation = useUpdateRecipe()
  const deleteMutation = useDeleteRecipe()
  const toggleFavoriteMutation = useToggleFavorite()

  const [mode, setMode] = useState<Mode>('view')
  const [confirmingDelete, setConfirmingDelete] = useState(false)
  // An adapted draft keeps the id of the recipe it was adapted from.
  const [adaptDraft, setAdaptDraft] = useState<
    { recipeId: string; draft: CreateRecipeDto } | null
  >(null)
  const [scaleError, setScaleError] = useState<string | null>(null)
  // This holds the servings and ingredients the edit form opened with, the
  // recipe they came from, and that recipe's id. A refetch during editing changes the
  // recipe but not this snapshot, so the refetched list cannot pass for an
  // edit, and a remounted form still pairs the count with the list sized for it.
  const [editSnapshot, setEditSnapshot] = useState<
    { recipeId: string; servings: number; ingredients: Ingredient[]; loaded: Recipe } | null
  >(null)

  // The adapt panel saves through its own mutation and reports it here.
  const [adaptSaving, setAdaptSaving] = useState(false)
  // Only one of these runs at a time in any editing mode: the edit form
  // updates, the adapt-edit form creates, the scale panel does either, and
  // the adapt panel creates.
  const saving = createMutation.isPending || updateMutation.isPending || adaptSaving

  const isCooking = searchParams.get('mode') === 'cook'
  const { data: enhanced } = useEnhancedInstructions(
    recipe?.id ?? '',
    isCooking && !!recipe,
  )

  const exitCooking = useCallback(() => {
    setSearchParams((prev) => {
      const next = new URLSearchParams(prev)
      next.delete('mode')
      return next
    }, { replace: true })
  }, [setSearchParams])

  useEffect(() => {
    // Cooking mode owns its own Escape handling (CookingView), so it can run
    // the progress-clearing exit path; this handler ignores Escape while
    // cooking to avoid a second, reset-skipping exit.
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || isCooking) return
      // The edit forms and the scale panel disable Cancel while their save is
      // in flight, and Escape must not abandon that save either.
      if (mode !== 'view' && saving) return
      if (mode !== 'view') {
        setMode('view')
        setAdaptDraft(null)
        setScaleError(null)
        return
      }
      if (confirmingDelete) {
        setConfirmingDelete(false)
        return
      }
      navigate('/recipes')
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [mode, confirmingDelete, navigate, isCooking, saving])

  if (!id) {
    return (
      <div className='p-6'>
        <EmptyState
          emoji='⚠️'
          title='Invalid recipe link'
          description='This page is missing its recipe ID.'
          action={{ label: 'Back to Recipes', onClick: () => navigate('/recipes') }}
        />
      </div>
    )
  }

  if (isLoading) {
    return <div className='p-6 text-stone-500 animate-pulse'>Loading recipe...</div>
  }

  if (error || !recipe) {
    return (
      <div className='p-6'>
        <EmptyState
          emoji='🔍'
          title='Recipe not found'
          description={error
            ? `Failed to load recipe: ${String(error)}`
            : "We couldn't find this recipe. It may have been deleted."}
          action={{ label: 'Back to Recipes', onClick: () => navigate('/recipes') }}
        />
      </div>
    )
  }

  const parsed = parseRecipe(recipe)
  const parentName = recipe.parent_name ?? null
  // The Edit button clears the snapshot, and history navigation keeps this
  // page mounted and in edit mode on another recipe, so both reach this block
  // to snapshot the recipe the form opens on. A snapshot taken on a different
  // recipe must not seed or judge this form in the meantime.
  if (mode === 'edit' && editSnapshot?.recipeId !== recipe.id) {
    setEditSnapshot({
      recipeId: recipe.id,
      servings: recipe.servings,
      ingredients: parsed.ingredients,
      loaded: recipe,
    })
  }
  const snapshot = editSnapshot?.recipeId === recipe.id ? editSnapshot : null
  const editServings = snapshot?.servings ?? recipe.servings
  const editIngredients = snapshot?.ingredients ?? parsed.ingredients
  // History navigation also keeps an adapted draft alive on another recipe.
  // The draft is dropped there, and adapt-edit mode, which has nothing left to
  // show, returns to the view, so no page offers to save another recipe's draft.
  if (adaptDraft && adaptDraft.recipeId !== recipe.id) {
    setAdaptDraft(null)
    if (mode === 'adapt-edit') setMode('view')
  }

  const handleUpdate = (formData: RecipeFormData) => {
    // Leaving an unedited list out lets the server rescale the stored amounts
    // when servings change. An unedited count is left out too, so a count
    // changed elsewhere during editing is not rescaled back to the old one.
    // An edited list always carries the count it was sized for; the server
    // never rescales a list it is sent, so the form warns when both change.
    const ingredientsEdited = !ingredientsEqual(formData.ingredients, editIngredients)
    const servingsEdited = formData.servings !== editServings
    const loaded = snapshot?.loaded ?? recipe
    const dto: UpdateRecipeDto = {
      name: formData.name,
      servings: servingsEdited || ingredientsEdited ? formData.servings : undefined,
      // An emptied field is sent as null only when it held a value when the
      // form opened, so a value another client wrote meanwhile survives.
      portion_size: clearableField(formData.portion_size, loaded.portion_size),
      instructions: formData.instructions,
      ingredients: ingredientsEdited ? formData.ingredients : undefined,
      tags: formData.tags,
      description: clearableField(formData.description, loaded.description),
      prep_time: clearableField(formData.prep_time, loaded.prep_time),
      cook_time: clearableField(formData.cook_time, loaded.cook_time),
      total_time: clearableField(formData.total_time, loaded.total_time),
      notes: clearableField(formData.notes, loaded.notes),
      icon: clearableField(formData.icon, loaded.icon),
      keeps_days: clearableField(formData.keeps_days, loaded.keeps_days),
      freezer_friendly: clearableField(formData.freezer_friendly, loaded.freezer_friendly),
      make_ahead_notes: clearableField(formData.make_ahead_notes?.trim(), loaded.make_ahead_notes),
    }
    updateMutation.mutate({ id: recipe.id, data: dto }, {
      onSuccess: () => {
        toast('Recipe updated')
        setMode('view')
      },
    })
  }

  const handleDelete = () => {
    deleteMutation.mutate(recipe.id, {
      onSuccess: () => {
        toast('Recipe deleted')
        navigate('/recipes')
      },
    })
  }

  const handleScaleSaveAsNew = (ingredients: Ingredient[], servings: number) => {
    const dto: CreateRecipeDto = {
      name: `${recipe.name} (${servings} servings)`,
      source: 'scaled',
      parent_recipe_id: recipe.id,
      servings,
      portion_size: parsed.portion_size ?? undefined,
      instructions: recipe.instructions,
      ingredients,
      tags: parsed.tags,
      description: recipe.description || undefined,
      prep_time: parsed.prep_time ?? undefined,
      cook_time: parsed.cook_time ?? undefined,
      total_time: parsed.total_time ?? undefined,
      notes: recipe.notes || undefined,
      icon: recipe.icon || undefined,
      keeps_days: recipe.keeps_days ?? undefined,
      freezer_friendly: recipe.freezer_friendly ?? undefined,
      make_ahead_notes: recipe.make_ahead_notes ?? undefined,
    }
    setScaleError(null)
    createMutation.mutate(dto, {
      onSuccess: (created) => {
        setMode('view')
        navigate(`/recipes/${created.slug}`)
      },
      onError: (err) => setScaleError(String(err)),
    })
  }

  const handleScaleUpdateInPlace = (ingredients: Ingredient[], servings: number) => {
    const dto: UpdateRecipeDto = { ingredients, servings }
    setScaleError(null)
    updateMutation.mutate({ id: recipe.id, data: dto }, {
      onSuccess: () => setMode('view'),
      onError: (err) => setScaleError(String(err)),
    })
  }

  const handleAdaptDraftSave = (formData: RecipeFormData) => {
    if (!adaptDraft) return
    const dto: CreateRecipeDto = {
      name: formData.name,
      source: adaptDraft.draft.source,
      parent_recipe_id: adaptDraft.draft.parent_recipe_id,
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
      onSuccess: (created) => {
        setMode('view')
        setAdaptDraft(null)
        navigate(`/recipes/${created.slug}`)
      },
    })
  }

  const backLink = (
    <Link
      to='/recipes'
      className='inline-flex items-center gap-1 text-sm text-stone-500 hover:text-primary-600 mb-4'
    >
      <IconArrowLeft className='w-4 h-4' />
      Back to Recipes
    </Link>
  )

  if (isCooking) {
    return (
      <CookingView
        parsed={parsed}
        onExit={exitCooking}
        // Text with nothing injected can still differ from the original in its
        // line endings, and a different text resets saved cooking progress.
        enhancedInstructions={enhanced && enhanced.injection_count > 0
          ? enhanced.enhanced_text
          : undefined}
      />
    )
  }

  if (mode === 'edit' || mode === 'adapt-edit') {
    const isAdaptEdit = mode === 'adapt-edit' && !!adaptDraft
    const formInitial: RecipeFormData = isAdaptEdit
      ? {
        name: adaptDraft!.draft.name,
        description: adaptDraft!.draft.description || '',
        prep_time: adaptDraft!.draft.prep_time,
        cook_time: adaptDraft!.draft.cook_time,
        total_time: adaptDraft!.draft.total_time,
        servings: adaptDraft!.draft.servings,
        portion_size: adaptDraft!.draft.portion_size,
        instructions: adaptDraft!.draft.instructions,
        ingredients: adaptDraft!.draft.ingredients,
        tags: adaptDraft!.draft.tags,
        notes: adaptDraft!.draft.notes || '',
        icon: adaptDraft!.draft.icon || '',
        // The draft is dropped unless it belongs to this recipe, so `recipe`
        // is its parent, whose make-ahead facts the draft starts from.
        keeps_days: recipe.keeps_days ?? undefined,
        freezer_friendly: recipe.freezer_friendly ?? undefined,
        make_ahead_notes: recipe.make_ahead_notes ?? '',
      }
      : {
        name: recipe.name,
        description: recipe.description || '',
        prep_time: parsed.prep_time ?? undefined,
        cook_time: parsed.cook_time ?? undefined,
        total_time: parsed.total_time ?? undefined,
        servings: editServings,
        portion_size: parsed.portion_size ?? undefined,
        instructions: recipe.instructions,
        ingredients: editIngredients,
        tags: parsed.tags,
        notes: recipe.notes || '',
        icon: recipe.icon || '',
        keeps_days: recipe.keeps_days ?? undefined,
        freezer_friendly: recipe.freezer_friendly ?? undefined,
        make_ahead_notes: recipe.make_ahead_notes ?? '',
      }
    return (
      <div className='p-6'>
        {backLink}
        <div
          className={`animate-slide-up ${isAdaptEdit ? 'panel-secondary' : 'panel-primary'}`}
        >
          <h3 className='font-semibold text-lg mb-3'>
            {isAdaptEdit ? 'Edit Adapted Recipe' : `Edit ${recipe.name}`}
          </h3>
          {/* The key remounts the form when history navigation lands on another recipe, so form state from the previous one cannot be saved onto it. */}
          <RecipeForm
            key={recipe.id}
            initialData={formInitial}
            onSubmit={isAdaptEdit ? handleAdaptDraftSave : handleUpdate}
            rescaleBaseline={isAdaptEdit
              ? undefined
              : { servings: editServings, ingredients: editIngredients }}
            onCancel={() => {
              setMode('view')
              setAdaptDraft(null)
            }}
            submitLabel={isAdaptEdit ? 'Save Adapted Recipe' : 'Save Changes'}
            saving={saving}
          />
          {(isAdaptEdit ? createMutation.error : updateMutation.error) && (
            <div className='mt-2 panel-error text-red-700 text-sm'>
              {String(isAdaptEdit ? createMutation.error : updateMutation.error)}
            </div>
          )}
        </div>
      </div>
    )
  }

  if (mode === 'scale') {
    return (
      <div className='p-6'>
        {backLink}
        <ScaleRecipePanel
          parsed={parsed}
          onSaveAsNew={handleScaleSaveAsNew}
          onUpdateInPlace={handleScaleUpdateInPlace}
          onCancel={() => {
            setMode('view')
            setScaleError(null)
          }}
          error={scaleError ?? undefined}
          saving={saving}
        />
      </div>
    )
  }

  if (mode === 'adapt') {
    return (
      <div className='p-6'>
        {backLink}
        <AdaptRecipePanel
          parsed={parsed}
          onComplete={(newSlug) => {
            setMode('view')
            navigate(`/recipes/${newSlug}`)
          }}
          onEdit={(draft) => {
            setAdaptDraft({ recipeId: recipe.id, draft })
            setMode('adapt-edit')
          }}
          onCancel={() => setMode('view')}
          onSavingChange={setAdaptSaving}
        />
      </div>
    )
  }

  return (
    <div className='p-6'>
      {backLink}
      <div className='grid grid-cols-1 md:grid-cols-2 gap-4'>
        <RecipeDetail
          // History navigation can keep this page mounted on another cached
          // recipe; the key keeps one recipe's enhanced view off the next.
          key={recipe.id}
          parsed={parsed}
          parentName={parentName}
          onEdit={() => {
            setEditSnapshot(null)
            setMode('edit')
          }}
          onScale={() => setMode('scale')}
          onAdapt={() => setMode('adapt')}
          onCook={() =>
            setSearchParams((prev) => {
              const next = new URLSearchParams(prev)
              next.set('mode', 'cook')
              return next
            })}
          onDelete={() => setConfirmingDelete(true)}
          onToggleFavorite={() => toggleFavoriteMutation.mutate(recipe.id)}
          onRatingChange={(rating) => updateMutation.mutate({ id: recipe.id, data: { rating } })}
          onRatingClear={() => updateMutation.mutate({ id: recipe.id, data: { rating: null } })}
          onClose={() => navigate('/recipes')}
          confirmingDelete={confirmingDelete}
          onConfirmDelete={handleDelete}
          onCancelDelete={() => setConfirmingDelete(false)}
        />
      </div>
    </div>
  )
}
