use crate::Segment;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::time::Duration;

const REFINEMENT_TIMEOUT: Duration = Duration::from_secs(180);
const REFINEMENT_ATTEMPTS: u32 = 2;

#[derive(Debug)]
struct JsonResponse {
    status: u16,
    body: Result<Value, ()>,
}

fn refinement_prompt(language: &str, context: &[String], texts: &[String]) -> String {
    let data = format!(
        "CONTEXT_JSON:{}\nINPUT_JSON:{}",
        serde_json::to_string(context).expect("string arrays serialize"),
        serde_json::to_string(texts).expect("string arrays serialize")
    );
    match language {
        "ja" => format!("音声認識の誤りを修正してください。同音異義語の漢字や助詞を文脈に基づいて直してください。前のバッチは読み取り専用の文脈です。入力と同じ数の文字列を含む配列を持つ、lines のみキーとする JSON オブジェクトを返してください。\n{data}"),
        "zh" => format!("请根据上下文纠正语音识别错误，包括同音汉字和助词。上一批内容仅供只读参考。只返回一个 JSON 对象，唯一键为 lines，其值为字符串数组，数量必须与输入完全相同。\n{data}"),
        "en" => format!("Correct speech recognition errors, including homophones and particles. The previous batch is read-only context. Return only a JSON object with the single key lines, whose value is an array of strings with exactly the same number of items as the input.\n{data}"),
        "es" => format!("Corrige los errores de reconocimiento del habla, incluyendo homónimos y partículas. El lote anterior es contexto de solo lectura. Devuelve solo un objeto JSON con la única clave lines, cuyo valor es un array de cadenas con exactamente el mismo número de elementos que la entrada.\n{data}"),
        "pt" => format!("Corrija erros de reconhecimento de fala, incluindo homônimos e partículas. O lote anterior é contexto somente leitura. Retorne apenas um objeto JSON com a única chave lines, cujo valor é um array de strings com exatamente o mesmo número de itens que a entrada.\n{data}"),
        "de" => format!("Korrigiere Fehler bei der Spracherkennung, einschließlich Homonyme und Partikeln. Der vorherige Batch ist readonly-Kontext. Gib nur ein JSON-Objekt mit dem einzelnen Schlüssel lines zurück, dessen Wert ein Array von Strings mit genau derselben Anzahl von Elementen wie die Eingabe ist.\n{data}"),
        "ru" => format!("Исправьте ошибки распознавания речи, включая омофоны и частицы. Предыдущая выборка — только контекст для чтения. Верните только JSON-объект с единственным ключом lines, значение которого — массив строк с точно тем же количеством элементов, что и вход.\n{data}"),
        _ => format!("Correct speech recognition errors, including homophones and particles. The previous batch is read-only context. Return only a JSON object with the single key lines, whose value is an array of strings with exactly the same number of items as the input.\n{data}"),
    }
}

/// Corpo da requisição no formato OpenAI, que o OpenRouter aceita em `/chat/completions`.
fn refinement_request(language: &str, model: &str, context: &[String], texts: &[String]) -> Value {
    json!({
        "model": model,
        "stream": false,
        "temperature": 0,
        "response_format": { "type": "json_object" },
        "messages": [{ "role": "user", "content": refinement_prompt(language, context, texts) }]
    })
}

fn api_error_message(body: &Value) -> Option<&str> {
    body.get("error")
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
}

/// Alguns modelos devolvem o JSON dentro de um bloco ```json ... ```.
fn strip_code_fence(content: &str) -> &str {
    let trimmed = content.trim();
    match trimmed.strip_prefix("```") {
        Some(rest) => {
            let rest = rest.strip_prefix("json").unwrap_or(rest).trim();
            rest.strip_suffix("```").unwrap_or(rest).trim()
        }
        None => trimmed,
    }
}

/// Aceita JSON puro, JSON dentro de um bloco de código ou JSON cercado por texto solto.
fn parse_model_json(content: &str) -> Option<Value> {
    let unfenced = strip_code_fence(content);
    if let Ok(value) = serde_json::from_str(unfenced) {
        return Some(value);
    }
    let start = unfenced.find('{')?;
    let end = unfenced.rfind('}')?;
    serde_json::from_str(unfenced.get(start..=end)?).ok()
}

/// Primeiros caracteres da resposta, só para diagnóstico no terminal local.
fn preview(content: &str) -> String {
    content
        .chars()
        .take(80)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn parse_refined_lines(response: &JsonResponse, expected: usize) -> Result<Vec<String>, String> {
    let body = response.body.as_ref().ok();
    if !(200..300).contains(&response.status) {
        return Err(match body.and_then(api_error_message) {
            Some(message) => format!("OpenRouter returned HTTP {}: {message}", response.status),
            None => format!("OpenRouter returned HTTP {}", response.status),
        });
    }
    let body = body.ok_or_else(|| "OpenRouter HTTP response body was not valid JSON".to_owned())?;
    if let Some(message) = api_error_message(body) {
        return Err(format!("OpenRouter error: {message}"));
    }
    let content = body
        .get("choices")
        .and_then(|choices| choices.get(0))
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenRouter response has no message content".to_owned())?;
    let parsed = parse_model_json(content).ok_or_else(|| {
        format!(
            "The model's reply was not valid JSON (it starts with: {})",
            preview(content)
        )
    })?;
    let lines = match parsed.get("lines").and_then(Value::as_array) {
        None => {
            let keys = parsed
                .as_object()
                .map(|object| object.keys().cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_else(|| "not a JSON object".to_owned());
            return Err(format!("OpenRouter JSON has no 'lines' array (found: {keys})"));
        }
        Some(lines) if lines.len() != expected => {
            return Err(format!(
                "OpenRouter returned {} lines, expected {expected}",
                lines.len()
            ));
        }
        Some(lines) if !lines.iter().all(Value::is_string) => {
            return Err("OpenRouter returned non-string items in 'lines'".to_owned());
        }
        Some(lines) => lines,
    };
    Ok(lines
        .iter()
        .map(|line| line.as_str().expect("validated string").to_owned())
        .collect())
}

fn refine_with<F>(
    segments: &[Segment],
    source_language: &str,
    model: &str,
    mut send: F,
) -> Vec<Segment>
where
    F: FnMut(&Value) -> Result<JsonResponse, String>,
{
    let mut result = segments.to_vec();
    let mut context = Vec::new();
    for start in (0..segments.len()).step_by(8) {
        let end = (start + 8).min(segments.len());
        let texts: Vec<_> = segments[start..end]
            .iter()
            .map(|segment| segment.text.clone())
            .collect();
        let body = refinement_request(source_language, model, &context, &texts);
        let refined = (1..=REFINEMENT_ATTEMPTS)
            .find_map(|attempt| {
                match send(&body).and_then(|response| parse_refined_lines(&response, texts.len())) {
                    Ok(lines) => {
                        eprintln!(
                            "OpenRouter refined segments {}-{} (model: {model}).",
                            start + 1,
                            end
                        );
                        Some(lines)
                    }
                    Err(error) => {
                        eprintln!(
                            "OpenRouter refinement attempt {attempt}/{REFINEMENT_ATTEMPTS} failed for segments {}-{}: {error}",
                            start + 1,
                            end
                        );
                        None
                    }
                }
            })
            .unwrap_or_else(|| {
                eprintln!("Keeping the original text for segments {}-{}.", start + 1, end);
                texts.clone()
            });
        for (index, text) in refined.iter().enumerate() {
            result[start + index].text.clone_from(text);
        }
        context = refined;
    }
    result
}

/// Só modelos gratuitos do OpenRouter: sufixo `:free` ou o roteador gratuito `openrouter/free`.
fn is_free_model(model: &str) -> bool {
    let model = model.trim();
    model == "openrouter/free" || model.ends_with(":free")
}

pub fn refine_segments(
    segments: &[Segment],
    source_language: &str,
    openrouter: &crate::openrouter::OpenRouterConfig,
    _config: &crate::config::AppConfig,
) -> Vec<Segment> {
    if !is_free_model(&openrouter.model) {
        eprintln!(
            "OpenRouter model '{}' is not a free model; skipping refinement to avoid charges. \
             Use 'openrouter/free' or a model whose name ends with ':free'.",
            openrouter.model
        );
        return segments.to_vec();
    }
    let client = match Client::builder().timeout(REFINEMENT_TIMEOUT).build() {
        Ok(client) => client,
        Err(error) => {
            eprintln!("Could not create OpenRouter client; keeping original text. {error}");
            return segments.to_vec();
        }
    };
    let url = format!("{}/chat/completions", openrouter.base_url.trim_end_matches('/'));
    refine_with(segments, source_language, &openrouter.model, |body| {
        let response = client
            .post(&url)
            .bearer_auth(&openrouter.api_key)
            .header("HTTP-Referer", &openrouter.app_url)
            .header("X-Title", &openrouter.app_title)
            .json(body)
            .send()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().map_err(|_| ());
        Ok(JsonResponse { status, body })
    })
}

fn translation_request(
    segments: &[Segment],
    source_language: &str,
    start: usize,
    end: usize,
) -> Value {
    let texts: Vec<_> = segments[start..end]
        .iter()
        .map(|segment| segment.text.clone())
        .collect();
    let context = segments[start.saturating_sub(30)..start]
        .iter()
        .chain(segments[end..(end + 30).min(segments.len())].iter())
        .map(|segment| segment.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut body = json!({ "text": texts, "target_lang": "EN-US" });
    if source_language != "auto" {
        body["source_lang"] = json!(source_language.to_uppercase());
    }
    if !context.is_empty() {
        body["context"] = json!(context);
    }
    body
}

fn parse_translations(response: JsonResponse, expected: usize) -> Result<Vec<String>, String> {
    if response.status == 456 {
        return Err("DeepL quota exceeded (HTTP 456).".to_owned());
    }
    if !(200..300).contains(&response.status) {
        return Err(format!("DeepL translation failed (HTTP {}).", response.status));
    }
    let payload = response
        .body
        .map_err(|_| "DeepL returned invalid JSON.".to_owned())?;
    let translations = payload
        .get("translations")
        .and_then(Value::as_array)
        .filter(|items| items.len() == expected)
        .filter(|items| items.iter().all(|item| item.get("text").and_then(Value::as_str).is_some()))
        .ok_or_else(|| "DeepL returned an unexpected number or format of translations.".to_owned())?;
    Ok(translations
        .iter()
        .map(|item| item["text"].as_str().expect("validated string").to_owned())
        .collect())
}

fn translate_with<F, W>(
    segments: &[Segment],
    source_language: &str,
    api_key: &str,
    mut send: F,
    mut wait: W,
) -> Result<Vec<Segment>, String>
where
    F: FnMut(&str, &Value) -> Result<JsonResponse, ()>,
    W: FnMut(Duration),
{
    let host = if api_key.ends_with(":fx") {
        "https://api-free.deepl.com"
    } else {
        "https://api.deepl.com"
    };
    let mut result = segments.to_vec();
    for start in (0..segments.len()).step_by(30) {
        let end = (start + 30).min(segments.len());
        let body = translation_request(segments, source_language, start, end);
        let mut response = None;
        for attempt in 0..3 {
            let current = send(&format!("{host}/v2/translate"), &body)
                .map_err(|_| "DeepL translation failed due to a network error.".to_owned())?;
            if (200..300).contains(&current.status) {
                response = Some(current);
                break;
            }
            if current.status == 456 {
                return Err("DeepL quota exceeded (HTTP 456).".to_owned());
            }
            if current.status != 429 && current.status < 500 {
                return Err(format!("DeepL translation failed (HTTP {}).", current.status));
            }
            if attempt == 2 {
                return Err(format!("DeepL translation failed after 3 attempts (HTTP {}).", current.status));
            }
            wait(Duration::from_millis(250 * 2_u64.pow(attempt)));
        }
        let texts = parse_translations(response.expect("successful response"), end - start)?;
        for (index, text) in texts.iter().enumerate() {
            result[start + index].text.clone_from(text);
        }
    }
    Ok(result)
}

/// Traduz os segmentos com a API real do DeepL.
/// Os detalhes dos erros de rede são descartados de propósito para não vazar a chave.
pub fn translate_segments(
    segments: &[Segment],
    source_language: &str,
    api_key: &str,
) -> Result<Vec<Segment>, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "Could not create DeepL client.".to_owned())?;
    let translated = translate_with(
        segments,
        source_language,
        api_key,
        |url, body| {
            let response = client
                .post(url)
                .header("Authorization", format!("DeepL-Auth-Key {api_key}"))
                .json(body)
                .send()
                .map_err(|_| ())?;
            let status = response.status().as_u16();
            let body = response.json::<Value>().map_err(|_| ());
            Ok(JsonResponse { status, body })
        },
        std::thread::sleep,
    )?;
    eprintln!("DeepL translated {} segments.", translated.len());
    Ok(translated)
}

#[cfg(test)]
mod tests {
    use super::{
        is_free_model, parse_refined_lines, parse_translations, refine_with,
        refinement_request, translate_with, JsonResponse,
    };
    use crate::Segment;
    use serde_json::{json, Value};
    use std::time::Duration;

    fn segments(count: usize) -> Vec<Segment> {
        (0..count)
            .map(|index| Segment {
                index: index + 1,
                start_ms: index as i64 * 1_000,
                end_ms: index as i64 * 1_000 + 500,
                text: format!("line {index}"),
            })
            .collect()
    }

    fn deepl_response(texts: &[String]) -> JsonResponse {
        JsonResponse {
            status: 200,
            body: Ok(json!({
                "translations": texts
                    .iter()
                    .map(|text| json!({ "text": format!("EN {text}") }))
                    .collect::<Vec<Value>>()
            })),
        }
    }

    fn chat_response(content: &str) -> JsonResponse {
        JsonResponse {
            status: 200,
            body: Ok(json!({ "choices": [{ "message": { "content": content } }] })),
        }
    }

    #[test]
    fn translation_replaces_text_in_order() {
        let result = translate_with(
            &segments(2),
            "ja",
            "key",
            |_, body| {
                let texts: Vec<String> = body["text"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|text| text.as_str().unwrap().to_owned())
                    .collect();
                Ok(deepl_response(&texts))
            },
            |_| {},
        );
        let translated = result.unwrap();
        assert_eq!(translated[0].text, "EN line 0");
        assert_eq!(translated[1].text, "EN line 1");
    }

    #[test]
    fn refinement_request_uses_the_openai_compatible_format() {
        let body = refinement_request("ja", "some/model", &[], &["a".to_owned()]);
        assert_eq!(body["model"], "some/model");
        assert_eq!(body["temperature"], 0);
        assert_eq!(body["response_format"]["type"], "json_object");
        assert!(body.get("format").is_none());
        assert!(body.get("options").is_none());
        assert!(body.get("keep_alive").is_none());
    }

    #[test]
    fn refinement_batches_eight_and_carries_only_previous_results() {
        let input = segments(20);
        let mut request_sizes = Vec::new();
        let mut contexts: Vec<Vec<String>> = Vec::new();
        let result = refine_with(&input, "ja", "model", |body| {
            let prompt = body["messages"][0]["content"].as_str().unwrap();
            let data = prompt.split("CONTEXT_JSON:").nth(1).unwrap();
            let (context, texts) = data.split_once("\nINPUT_JSON:").unwrap();
            let context: Vec<String> = serde_json::from_str(context).unwrap();
            let texts: Vec<String> = serde_json::from_str(texts).unwrap();
            request_sizes.push(texts.len());
            contexts.push(context);
            Ok(chat_response(&json!({ "lines": texts }).to_string()))
        });
        let text_of = |range: std::ops::Range<usize>| -> Vec<String> {
            input[range].iter().map(|segment| segment.text.clone()).collect()
        };
        assert_eq!(result.len(), 20);
        assert_eq!(request_sizes, vec![8, 8, 4]);
        assert!(contexts[0].is_empty());
        assert_eq!(contexts[1], text_of(0..8));
        assert_eq!(contexts[2], text_of(8..16));
    }

    #[test]
    fn refined_lines_reject_wrong_count() {
        let response = chat_response("{\"lines\":[\"a\"]}");
        assert!(parse_refined_lines(&response, 2).is_err());
    }

    #[test]
    fn refined_lines_errors_say_what_was_wrong() {
        let wrong_count = chat_response("{\"lines\":[\"a\"]}");
        let error = parse_refined_lines(&wrong_count, 2).unwrap_err();
        assert!(error.contains("1 lines") && error.contains("expected 2"));

        let wrong_key = chat_response("{\"result\":[\"a\",\"b\"]}");
        let error = parse_refined_lines(&wrong_key, 2).unwrap_err();
        assert!(error.contains("result"));

        let not_strings = chat_response("{\"lines\":[1,2]}");
        let error = parse_refined_lines(&not_strings, 2).unwrap_err();
        assert!(error.contains("non-string"));
    }

    #[test]
    fn refinement_retries_once_when_the_first_reply_is_unusable() {
        let input = segments(2);
        let mut calls = 0;
        let result = refine_with(&input, "ja", "model", |body| {
            calls += 1;
            if calls == 1 {
                return Ok(chat_response("sorry, I cannot do that"));
            }
            let prompt = body["messages"][0]["content"].as_str().unwrap();
            let texts: Vec<String> =
                serde_json::from_str(prompt.split("INPUT_JSON:").nth(1).unwrap()).unwrap();
            let fixed: Vec<String> = texts.iter().map(|text| format!("fixed {text}")).collect();
            Ok(chat_response(&json!({ "lines": fixed }).to_string()))
        });
        assert_eq!(calls, 2);
        assert_eq!(result[0].text, "fixed line 0");
        assert_eq!(result[1].text, "fixed line 1");
    }

    #[test]
    fn refinement_keeps_the_original_text_after_all_attempts_fail() {
        let input = segments(2);
        let result = refine_with(&input, "ja", "model", |_| Ok(chat_response("not json at all")));
        assert_eq!(result[0].text, "line 0");
        assert_eq!(result[1].text, "line 1");
    }

    #[test]
    fn refined_lines_accept_json_surrounded_by_text() {
        let response = chat_response(
            "Sure! Here is the result: {\"lines\":[\"a\",\"b\"]} Hope this helps.",
        );
        assert_eq!(parse_refined_lines(&response, 2).unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn invalid_json_errors_show_where_it_failed() {
        let not_json = chat_response("I cannot comply");
        let error = parse_refined_lines(&not_json, 1).unwrap_err();
        assert!(error.contains("not valid JSON") && error.contains("I cannot comply"));

        let broken_body = JsonResponse { status: 200, body: Err(()) };
        let error = parse_refined_lines(&broken_body, 1).unwrap_err();
        assert!(error.contains("HTTP response body"));
    }

    #[test]
    fn refined_lines_accept_code_fenced_json() {
        let response = chat_response("```json\n{\"lines\":[\"a\",\"b\"]}\n```");
        assert_eq!(parse_refined_lines(&response, 2).unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn refinement_reports_the_api_error_message() {
        let response = JsonResponse {
            status: 401,
            body: Ok(json!({ "error": { "message": "No auth credentials found" } })),
        };
        let error = parse_refined_lines(&response, 1).unwrap_err();
        assert!(error.contains("401"));
        assert!(error.contains("No auth credentials found"));
    }

    #[test]
    fn only_free_openrouter_models_are_allowed() {
        assert!(is_free_model("openrouter/free"));
        assert!(is_free_model("meta-llama/llama-3.3-70b-instruct:free"));
        assert!(!is_free_model("openai/gpt-4o"));
        assert!(!is_free_model("openrouter/auto"));
        assert!(!is_free_model(""));
    }

    #[test]
    fn translation_retries_rate_limits_with_exponential_delays() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        let result = translate_with(
            &segments(1),
            "zh",
            "key",
            |_, _| {
                attempts += 1;
                if attempts == 1 {
                    Ok(JsonResponse { status: 429, body: Err(()) })
                } else {
                    Ok(deepl_response(&["translated".into()]))
                }
            },
            |duration| delays.push(duration),
        );
        assert_eq!(result.unwrap()[0].text, "EN translated");
        assert_eq!(attempts, 2);
        assert_eq!(delays, [Duration::from_millis(250)]);
    }

    #[test]
    fn translation_errors_do_not_include_the_api_key() {
        let key = "secret:fx";
        let error = translate_with(
            &segments(1),
            "ja",
            key,
            |_, _| Ok(JsonResponse { status: 456, body: Err(()) }),
            |_| {},
        )
        .unwrap_err();
        assert!(error.contains("quota"));
        assert!(!error.contains(key));
        assert!(parse_translations(
            JsonResponse { status: 200, body: Ok(json!({ "translations": [] })) },
            1
        )
        .is_err());
    }
}
