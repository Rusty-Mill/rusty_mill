//! Minimal HTTP/1.1 client for an OpenAI-compatible transcription endpoint
//! (`POST /v1/audio/transcriptions`, multipart upload of one WAV file) —
//! lets `whisper-talk-llama` hand speech-to-text to a server with a GPU
//! (whisper.cpp's `whisper-server`, say) instead of transcribing locally.
//! Hand-rolled over `std::net::TcpStream` like [`crate::llm_client`]: one
//! request per connection, `Content-Length` framing only.

use std::io::Write;
use std::net::TcpStream;
use std::time::Duration;

use crate::llm_client::{extract_error, read_response};

const BOUNDARY: &str = "rusty-whisper-stt-boundary-7f3a9c";

pub struct SttClient {
    host: String,
    port: u16,
    path: String,
    timeout: Duration,
}

impl SttClient {
    pub fn new(host: impl Into<String>, port: u16, path: impl Into<String>) -> Self {
        SttClient {
            host: host.into(),
            port,
            path: path.into(),
            timeout: Duration::from_secs(60),
        }
    }

    /// Uploads `samples` (mono f32 in `-1.0..=1.0`) as a 16-bit WAV and
    /// returns the server's transcript (`text` in its JSON reply), trimmed.
    pub fn transcribe(&self, samples: &[f32], sample_rate: u32) -> Result<String, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let body = build_multipart_body(&encode_wav_pcm16(samples, sample_rate));

        let mut stream =
            TcpStream::connect(&addr).map_err(|e| format!("connect to {addr}: {e}"))?;
        stream.set_read_timeout(Some(self.timeout)).ok();
        stream.set_write_timeout(Some(self.timeout)).ok();

        let head = format!(
            "POST {} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Content-Type: multipart/form-data; boundary={BOUNDARY}\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n",
            self.path,
            body.len(),
        );
        stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(&body))
            .map_err(|e| format!("write to {addr}: {e}"))?;

        let (status, resp_body) =
            read_response(&mut stream).map_err(|e| format!("read from {addr}: {e}"))?;
        if !(200..300).contains(&status) {
            return Err(format!(
                "{addr} returned HTTP {status}: {}",
                extract_error(&resp_body)
            ));
        }
        extract_text(&resp_body)
    }
}

/// A canonical 44-byte-header mono PCM16 WAV; samples are clamped.
fn encode_wav_pcm16(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn build_multipart_body(wav: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 512);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\n\
             Content-Disposition: form-data; name=\"response_format\"\r\n\
             \r\n\
             json\r\n\
             --{BOUNDARY}\r\n\
             Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n\
             Content-Type: audio/wav\r\n\
             \r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

fn extract_text(body: &str) -> Result<String, String> {
    let value = crate::json::parse(body).map_err(|e| format!("invalid JSON response: {e}"))?;
    value
        .get("text")
        .and_then(crate::json::Value::as_str)
        .map(|s| s.trim().to_string())
        .ok_or_else(|| format!("unexpected response shape: {body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn encode_wav_has_canonical_header_and_clamped_samples() {
        let wav = encode_wav_pcm16(&[0.0, 2.0, -2.0], 16000);
        assert_eq!(wav.len(), 44 + 6);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes([wav[44], wav[45]]), 0);
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), i16::MAX);
        assert_eq!(i16::from_le_bytes([wav[48], wav[49]]), -i16::MAX);
    }

    #[test]
    fn encoded_wav_round_trips_through_this_crates_reader() {
        let wav = encode_wav_pcm16(&[0.0, 0.5, -0.5], 16000);
        let data = crate::wav::read_wav(&mut wav.as_slice()).unwrap();
        assert_eq!(data.samples.len(), 3);
        assert!((data.samples[1] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn extract_text_trims_and_rejects_other_shapes() {
        assert_eq!(extract_text(r#"{"text":" hello \n"}"#), Ok("hello".into()));
        assert!(extract_text(r#"{"error":"x"}"#).is_err());
        assert!(extract_text("not json").is_err());
    }

    /// Serves one canned response and returns the raw request it received.
    fn serve_once(response: &'static str) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            let end = format!("--{BOUNDARY}--\r\n");
            while !request.ends_with(end.as_bytes()) {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            stream.write_all(response.as_bytes()).unwrap();
            request
        });
        (port, handle)
    }

    #[test]
    fn transcribe_uploads_a_wav_and_returns_the_text() {
        let (port, server) =
            serve_once("HTTP/1.1 200 OK\r\nContent-Length: 22\r\n\r\n{\"text\":\" hi there \"}\n");
        let client = SttClient::new("127.0.0.1", port, "/v1/audio/transcriptions");
        assert_eq!(client.transcribe(&[0.0; 160], 16000), Ok("hi there".into()));

        let request = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
        assert!(request.starts_with("POST /v1/audio/transcriptions HTTP/1.1\r\n"));
        assert!(request.contains("name=\"file\"; filename=\"audio.wav\""));
        assert!(request.contains("RIFF"));
    }

    #[test]
    fn transcribe_reports_a_server_error() {
        let (port, server) = serve_once(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 12\r\n\r\nmodel failed",
        );
        let client = SttClient::new("127.0.0.1", port, "/inference");
        let err = client.transcribe(&[0.0; 16], 16000).unwrap_err();
        assert!(
            err.contains("HTTP 500") && err.contains("model failed"),
            "{err}"
        );
        server.join().unwrap();
    }

    #[test]
    fn transcribe_errors_on_connection_refused() {
        let client = SttClient::new("127.0.0.1", 1, "/inference");
        assert!(client
            .transcribe(&[], 16000)
            .unwrap_err()
            .contains("connect to"));
    }
}
