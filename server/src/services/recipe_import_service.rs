use std::fmt;
use std::net::IpAddr;

use serde::Serialize;
use url::Url;

use crate::dto::CreateRecipeDto;
use crate::services::claude_client::{ClaudeClient, ClaudeError};
use crate::services::recipe_adapter::strip_code_fences;

/// Result of an AI import: the extracted recipe DTO plus token usage
#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub recipe: CreateRecipeDto,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// The recipe text of a web page, as [`RecipeImportService::read_page`]
/// returns it.
#[derive(Debug)]
pub struct PageText {
    /// The page's schema.org recipe data when it has any, otherwise its
    /// visible text.
    pub text: String,
    /// True when `text` was cut at the length cap, so the end is missing.
    pub truncated: bool,
}

/// Errors that can occur during recipe import
#[derive(Debug)]
pub enum ImportError {
    NetworkError(String),
    /// SSRF guard rejection: the URL resolves to a loopback / private /
    /// link-local / CGNAT / unique-local address. Distinct from
    /// `NetworkError` so callers can show "use a public URL" rather than
    /// generic "couldn't reach the page" wording. Payload is the host.
    PrivateNetwork(String),
    PdfError(String),
    ContentTooShort,
    AiError(ClaudeError),
    ParseError(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::NetworkError(msg) => write!(f, "Network error: {}", msg),
            ImportError::PrivateNetwork(host) => {
                write!(
                    f,
                    "URLs pointing to private/internal networks are not allowed (host: {})",
                    host
                )
            }
            ImportError::PdfError(msg) => write!(f, "PDF error: {}", msg),
            ImportError::ContentTooShort => {
                write!(
                    f,
                    "Could not extract enough text. The file may be scanned or image-based."
                )
            }
            ImportError::AiError(e) => write!(f, "AI error: {}", e),
            ImportError::ParseError(msg) => write!(f, "Parse error: {}", msg),
        }
    }
}

impl From<ClaudeError> for ImportError {
    fn from(e: ClaudeError) -> Self {
        ImportError::AiError(e)
    }
}

const MAX_CONTENT_CHARS: usize = 50_000;
pub const MIN_CONTENT_CHARS: usize = 50;

pub struct RecipeImportService;

impl RecipeImportService {
    /// Fetch a recipe page and return the text a reader needs to extract the
    /// recipe from it. No model is called, so this needs no API key.
    ///
    /// # Errors
    ///
    /// Returns [`ImportError::NetworkError`] or [`ImportError::PrivateNetwork`]
    /// when the page cannot be fetched, and [`ImportError::ContentTooShort`]
    /// when it holds too little text to be a recipe.
    pub async fn read_page(url: &str) -> Result<PageText, ImportError> {
        let html = Self::fetch_url(url).await?;
        Self::page_text(&html)
    }

    /// Reduce a page's HTML to its recipe text, cut at [`MAX_CONTENT_CHARS`].
    //
    // `extract_content` returns JSON-LD at full length, and a site's block can
    // hold every review and related recipe, so the cap is applied here too.
    fn page_text(html: &str) -> Result<PageText, ImportError> {
        let content = Self::extract_content(html);
        if content.trim().len() < MIN_CONTENT_CHARS {
            return Err(ImportError::ContentTooShort);
        }
        let text = truncate_content(&content, MAX_CONTENT_CHARS);
        Ok(PageText {
            truncated: text.len() < content.len(),
            text: text.to_string(),
        })
    }

    /// Read a PDF file and extract a recipe via AI
    pub async fn import_from_pdf(
        api_key: &str,
        model: &str,
        file_path: &str,
    ) -> Result<ImportResult, ImportError> {
        let text = Self::read_pdf(file_path).map_err(|e| ImportError::PdfError(e.to_string()))?;

        if text.len() < MIN_CONTENT_CHARS {
            return Err(ImportError::ContentTooShort);
        }

        let truncated = truncate_content(&text, MAX_CONTENT_CHARS);
        Self::extract_recipe_with_ai(api_key, model, truncated, "pdf_import").await
    }

    /// Extract a recipe from in-memory PDF bytes via AI (used for web file uploads)
    pub async fn import_from_pdf_bytes(
        api_key: &str,
        model: &str,
        bytes: &[u8],
    ) -> Result<ImportResult, ImportError> {
        let text = pdf_extract::extract_text_from_mem(bytes).map_err(|e| {
            ImportError::PdfError(format!("Could not extract text from PDF: {}", e))
        })?;

        if text.len() < MIN_CONTENT_CHARS {
            return Err(ImportError::ContentTooShort);
        }

        let truncated = truncate_content(&text, MAX_CONTENT_CHARS);
        Self::extract_recipe_with_ai(api_key, model, truncated, "pdf_import").await
    }

    pub async fn fetch_url(url: &str) -> Result<String, ImportError> {
        validate_url(url).await?;

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ImportError::NetworkError(e.to_string()))?;

        let response = client
            .get(url)
            .header("User-Agent", "fewd-meal-planner/0.1")
            .send()
            .await
            .map_err(|e| ImportError::NetworkError(e.to_string()))?;

        if !response.status().is_success() {
            return Err(ImportError::NetworkError(format!(
                "HTTP {}",
                response.status()
            )));
        }

        // Cap response body at 5 MB to prevent memory exhaustion
        let bytes = response
            .bytes()
            .await
            .map_err(|e| ImportError::NetworkError(e.to_string()))?;
        if bytes.len() > 5 * 1024 * 1024 {
            return Err(ImportError::NetworkError(
                "Response too large (max 5 MB)".to_string(),
            ));
        }
        String::from_utf8(bytes.to_vec())
            .map_err(|e| ImportError::NetworkError(format!("Invalid UTF-8 response: {}", e)))
    }

    /// Try JSON-LD extraction first (most token-efficient), fall back to html2text
    pub fn extract_content(html: &str) -> String {
        // Try to find JSON-LD recipe data — recipe sites almost always include this
        if let Some(jsonld) = extract_jsonld_recipe(html) {
            return jsonld;
        }

        // Cap raw HTML before parsing to prevent excessive memory use (2 MB)
        let capped = truncate_content(html, 2 * 1024 * 1024);
        let text = html2text::from_read(capped.as_bytes(), 120).unwrap_or_default();
        truncate_content(&text, MAX_CONTENT_CHARS).to_string()
    }

    fn read_pdf(path: &str) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Could not read file: {}", e))?;
        pdf_extract::extract_text_from_mem(&bytes)
            .map_err(|e| format!("Could not extract text from PDF: {}", e))
    }

    async fn extract_recipe_with_ai(
        api_key: &str,
        model: &str,
        content: &str,
        source: &str,
    ) -> Result<ImportResult, ImportError> {
        let system_prompt = Self::build_system_prompt();
        let user_message = format!(
            "Extract the recipe from the following content and return it as JSON:\n\n{}",
            content
        );

        let response =
            ClaudeClient::send_message(api_key, model, Some(&system_prompt), &user_message).await?;

        let cleaned = strip_code_fences(&response.text);
        let mut dto: CreateRecipeDto = serde_json::from_str(&cleaned)
            .map_err(|e| ImportError::ParseError(format!("Failed to parse recipe JSON: {}", e)))?;

        dto.source = source.to_string();
        dto.parent_recipe_id = None;

        // Defensive: if Claude returned a comma'd name without filling `prep`,
        // peel the prep clause off so the shopping aggregator can collapse
        // variants. The system prompt asks Claude for the split shape, but
        // models occasionally backslide on edge cases.
        for ing in dto.ingredients.iter_mut() {
            let (name, prep) = crate::services::ingredient_splitter::normalize(
                std::mem::take(&mut ing.name),
                ing.prep.take(),
            );
            ing.name = name;
            ing.prep = prep;
        }

        Ok(ImportResult {
            recipe: dto,
            input_tokens: response.input_tokens,
            output_tokens: response.output_tokens,
        })
    }

    pub(crate) fn build_system_prompt() -> String {
        r#"You are a recipe extraction assistant. You will be given content from a webpage or document that contains a recipe. Extract the recipe and return it as structured JSON.

Return ONLY valid JSON matching this exact schema (no markdown fences, no commentary, no explanation outside the JSON):

{
  "name": "string",
  "description": "string or null",
  "source": "url_import",
  "parent_recipe_id": null,
  "servings": integer,
  "instructions": "string (full step-by-step instructions)",
  "ingredients": [
    {
      "name": "string (the purchasable thing — what you'd put on a shopping list)",
      "prep": "string or null (preparation form: 'minced', 'thinly sliced', 'cut into wedges')",
      "amount": {"type": "single", "value": number} OR {"type": "range", "min": number, "max": number},
      "unit": "string",
      "notes": "string or null"
    }
  ],
  "tags": ["string"],
  "notes": "string or null",
  "icon": "string (single emoji) or null",
  "nutrition_per_serving": {
    "calories": integer or null,
    "protein_grams": integer or null,
    "carbs_grams": integer or null,
    "fat_grams": integer or null,
    "notes": "string or null"
  } or null,
  "prep_time": {"value": integer, "unit": "minutes"} or null,
  "cook_time": {"value": integer, "unit": "minutes"} or null,
  "total_time": {"value": integer, "unit": "minutes"} or null,
  "portion_size": {"value": number, "unit": "string"} or null
}

Rules:
- Extract all ingredients with accurate amounts, units, and names
- For each ingredient, split the purchasable identity from the preparation form. Put the thing you'd buy at the grocery store in `name` ("garlic", "lemon", "chicken thighs"), and the preparation/cut/state in `prep` ("minced", "thinly sliced", "cut into wedges for serving"). If there is no prep clause, set `prep` to null. Distinct purchasable varietals stay in `name` — "boneless skinless chicken breast" and "whole chicken" are DIFFERENT names, not name+prep variants.
- Preserve the full instructions as written
- Include prep/cook/total time if mentioned
- Include nutrition info if available
- Add relevant tags (e.g., "vegetarian", "quick", "dessert")
- If the content contains multiple recipes, extract only the primary/main recipe
- If ingredient amounts are written as fractions (e.g., "1/2 cup"), convert to decimal (0.5)
- Default to 4 servings if not specified
- IMPORTANT: ingredient amount values must ALWAYS be numbers, never null. Use 0 for "to taste" or unspecified amounts
- IMPORTANT: ingredient "unit" must ALWAYS be a string, never null. Use "" (empty string) for unitless items
- If the recipe specifies a yield in countable items (e.g., "makes 36 cookies", "yields 12 muffins"), set portion_size to describe each serving (e.g., {"value": 2, "unit": "cookies"}) and set servings to the total yield divided by the portion value (e.g., 18 servings of 2 cookies). If the recipe just says "serves 4" with no countable yield, set portion_size to null"#
            .to_string()
    }
}

/// Validate that a URL is safe to fetch (no SSRF to internal networks)
async fn validate_url(raw: &str) -> Result<(), ImportError> {
    let parsed =
        Url::parse(raw).map_err(|e| ImportError::NetworkError(format!("Invalid URL: {}", e)))?;

    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(ImportError::NetworkError(format!(
                "Unsupported URL scheme: {}",
                scheme
            )));
        }
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| ImportError::NetworkError("URL has no host".to_string()))?;

    // Resolve hostname to check for private IPs (use spawn_blocking to avoid
    // blocking the Tokio worker thread during DNS resolution)
    let addrs: Vec<IpAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => {
            let host_owned = host.to_string();
            tokio::task::spawn_blocking(move || {
                use std::net::ToSocketAddrs;
                (host_owned.as_str(), 0u16)
                    .to_socket_addrs()
                    .map(|iter| iter.map(|sa| sa.ip()).collect::<Vec<_>>())
            })
            .await
            // spawn_blocking panicked — treat as DNS failure, allow through
            .unwrap_or(Ok(vec![]))
            // DNS resolution failed — allow through (reqwest will fail with a clear error)
            .unwrap_or_default()
        }
    };

    for addr in &addrs {
        if is_private_ip(addr) {
            return Err(ImportError::PrivateNetwork(host.to_string()));
        }
    }

    Ok(())
}

fn is_private_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()                        // 127.0.0.0/8
                || v4.is_private()                   // 10/8, 172.16/12, 192.168/16
                || v4.is_link_local()                // 169.254/16
                || v4.is_broadcast()                 // 255.255.255.255
                || v4.is_unspecified()               // 0.0.0.0
                || v4.octets()[0] == 100 && v4.octets()[1] >= 64 && v4.octets()[1] <= 127
            // CGNAT 100.64/10
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()                         // ::1
                || v6.is_unspecified()               // ::
                || {
                    let first = v6.segments()[0];
                    (first & 0xffc0) == 0xfe80        // link-local fe80::/10
                        || (first & 0xfe00) == 0xfc00 // unique-local fc00::/7
                }
        }
    }
}

/// Extract JSON-LD recipe data from HTML if present.
///
/// A block listing ingredients wins over an earlier one that only mentions
/// recipes, such as a breadcrumb trail linking to `/recipes/`.
fn extract_jsonld_recipe(html: &str) -> Option<String> {
    let mut first_mention = None;
    // Look for <script type="application/ld+json"> blocks
    let mut search_from = 0;
    while let Some(start) = html[search_from..].find("<script type=\"application/ld+json\">") {
        let abs_start = search_from + start;
        let content_start = abs_start + "<script type=\"application/ld+json\">".len();

        if let Some(end) = html[content_start..].find("</script>") {
            let json_str = &html[content_start..content_start + end];

            // Check if this JSON-LD contains recipe data
            if json_str.contains("\"recipeIngredient\"") {
                return Some(label_jsonld(json_str));
            }
            if first_mention.is_none()
                && (json_str.contains("Recipe") || json_str.contains("recipe"))
            {
                first_mention = Some(label_jsonld(json_str));
            }

            search_from = content_start + end;
        } else {
            break;
        }
    }

    first_mention
}

fn label_jsonld(json: &str) -> String {
    format!("JSON-LD structured recipe data:\n{}", json.trim())
}

fn truncate_content(content: &str, max_chars: usize) -> &str {
    if content.len() <= max_chars {
        return content;
    }
    // Find a char boundary at or before max_chars
    let mut end = max_chars;
    while !content.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    &content[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_jsonld_recipe() {
        let html = r#"<html><head>
            <script type="application/ld+json">{"@type":"Recipe","name":"Test"}</script>
            </head></html>"#;
        let result = extract_jsonld_recipe(html);
        assert!(result.is_some());
        assert!(result.unwrap().contains("Recipe"));
    }

    #[test]
    fn jsonld_with_ingredients_wins_over_an_earlier_mention() {
        let html = r#"<html><head>
            <script type="application/ld+json">{"@type":"BreadcrumbList","item":"/recipes/quiche"}</script>
            <script type="application/ld+json">{"@type":"Recipe","recipeIngredient":["3 large eggs"]}</script>
            </head></html>"#;
        let found = extract_jsonld_recipe(html).expect("page has recipe data");
        assert!(found.contains("3 large eggs"), "{found}");
    }

    #[test]
    fn page_text_returns_the_visible_text_of_a_page_without_jsonld() {
        let html = "<html><body><h1>Potato Crust Quiche</h1>\
            <p>500g baby potatoes, 3 large eggs, 4 large egg whites</p></body></html>";
        let page = RecipeImportService::page_text(html).expect("page has enough text");
        assert!(page.text.contains("4 large egg whites"), "{}", page.text);
        assert!(!page.truncated);
    }

    #[test]
    fn page_text_rejects_a_page_with_too_little_text() {
        // A login wall or a script-rendered page leaves almost nothing.
        let result = RecipeImportService::page_text("<html><body><p>Log in</p></body></html>");
        assert!(matches!(result, Err(ImportError::ContentTooShort)));
    }

    #[test]
    fn page_text_caps_long_jsonld_and_says_so() {
        let html = format!(
            r#"<script type="application/ld+json">{{"recipeIngredient":["egg"],"review":"{}"}}</script>"#,
            "x".repeat(MAX_CONTENT_CHARS)
        );
        let page = RecipeImportService::page_text(&html).expect("page has enough text");
        assert!(page.truncated);
        assert_eq!(page.text.len(), MAX_CONTENT_CHARS);
    }

    #[test]
    fn test_extract_jsonld_no_recipe() {
        let html = r#"<html><head>
            <script type="application/ld+json">{"@type":"WebPage","name":"Home"}</script>
            </head></html>"#;
        let result = extract_jsonld_recipe(html);
        assert!(result.is_none());
    }

    #[test]
    fn test_extract_jsonld_missing() {
        let html = "<html><body>No JSON-LD here</body></html>";
        let result = extract_jsonld_recipe(html);
        assert!(result.is_none());
    }

    #[test]
    fn test_truncate_content() {
        let content = "Hello, world!";
        assert_eq!(truncate_content(content, 100), "Hello, world!");
        assert_eq!(truncate_content(content, 5), "Hello");
    }

    #[test]
    fn test_truncate_content_unicode() {
        let content = "Héllo";
        // é is 2 bytes (0xC3 0xA9), so byte index 2 is mid-char — backs up to 1
        let result = truncate_content(content, 2);
        assert_eq!(result, "H");
        // At 3 we get the full "Hé"
        let result = truncate_content(content, 3);
        assert_eq!(result, "Hé");
    }
}
