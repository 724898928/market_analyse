use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

pub(crate) async fn fetch_url(http: &reqwest::Client, https_url: &str) -> Result<Vec<u8>, String> {
    let mut last_error = String::new();

    for attempt in 0..2 {
        match http.get(https_url).send().await {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    match response.bytes().await {
                        Ok(bytes) => return Ok(bytes.to_vec()),
                        Err(error) => last_error = format!("读取响应失败: {error}"),
                    }
                } else {
                    last_error = format!("行情接口返回 HTTP {status}");
                    if status.is_client_error() {
                        return Err(last_error);
                    }
                }
            }
            Err(error) => last_error = format!("网络请求失败: {error}"),
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }

    let Some(rest) = https_url.strip_prefix("https://") else {
        return Err(last_error);
    };
    let http_url = format!("http://{rest}");

    match http.get(&http_url).send().await {
        Ok(response) => {
            let status = response.status();
            if !status.is_success() {
                return Err(format!("{last_error}；HTTP 备用通道返回 HTTP {status}"));
            }
            response
                .bytes()
                .await
                .map(|bytes| bytes.to_vec())
                .map_err(|error| format!("{last_error}；HTTP 备用通道读取失败: {error}"))
        }
        Err(error) => Err(format!("{last_error}；HTTP 备用通道失败: {error}")),
    }
}

pub(crate) fn value_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.parse::<f64>().ok(),
        _ => None,
    }
}

pub(crate) fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

pub(crate) fn field_f64(fields: &HashMap<String, Value>, key: &str) -> Option<f64> {
    fields.get(key).and_then(value_as_f64)
}

pub(crate) fn field_string(fields: &HashMap<String, Value>, key: &str) -> Option<String> {
    fields.get(key).and_then(value_as_string)
}
