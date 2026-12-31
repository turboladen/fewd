export interface Person {
  id: string
  name: string
  birthdate: string
  dietary_goals: string | null
  dislikes: string
  favorites: string
  notes: string | null
  drink_preferences: string | null
  drink_dislikes: string | null
  calorie_target: number | null
  protein_target_grams: number | null
  carbs_target_grams: number | null
  fat_target_grams: number | null
  is_active: boolean
  created_at: string
  updated_at: string
  // First 8 chars of the plaintext MCP bearer token, persisted server-side
  // for UI identification ("Token starts with abc12345…"). Null when no
  // token is currently provisioned. The hash itself never crosses the
  // wire — it's #[serde(skip_serializing)] on the entity.
  mcp_token_fingerprint: string | null
}

export interface ProvisionMcpTokenResponse {
  token: string
  fingerprint: string
}

export interface CreatePersonDto {
  name: string
  birthdate: string
  dietary_goals?: string
  dislikes: string[]
  favorites: string[]
  notes?: string
  drink_preferences?: string[]
  drink_dislikes?: string[]
  calorie_target?: number
  protein_target_grams?: number
  carbs_target_grams?: number
  fat_target_grams?: number
}

/** A field set to `null` clears it; an absent field is left unchanged. */
export interface UpdatePersonDto {
  name?: string
  birthdate?: string
  dietary_goals?: string | null
  dislikes?: string[]
  favorites?: string[]
  notes?: string | null
  is_active?: boolean
  drink_preferences?: string[]
  drink_dislikes?: string[]
  calorie_target?: number | null
  protein_target_grams?: number | null
  carbs_target_grams?: number | null
  fat_target_grams?: number | null
}

export function parsePerson(person: Person) {
  return {
    ...person,
    dislikes: JSON.parse(person.dislikes) as string[],
    favorites: JSON.parse(person.favorites) as string[],
    drink_preferences: person.drink_preferences
      ? JSON.parse(person.drink_preferences) as string[]
      : [],
    drink_dislikes: person.drink_dislikes
      ? JSON.parse(person.drink_dislikes) as string[]
      : [],
  }
}
