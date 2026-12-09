use std::env;
use std::process::ExitCode;

use write_it_core::{prefer_model, Mode, OllamaClient, DEFAULT_OLLAMA_URL};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(1)
        }
    }
}

fn run() -> anyhow::Result<()> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") || args.is_empty() {
        print_usage();
        return Ok(());
    }

    let url = take_option(&mut args, "--url")
        .or_else(|| env::var("WRITEIT_OLLAMA_URL").ok())
        .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string());
    let model_flag = take_option(&mut args, "--model").or_else(|| env::var("WRITEIT_MODEL").ok());
    let list_models = take_flag(&mut args, "--list-models");
    let demo = take_flag(&mut args, "--demo");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = OllamaClient::new(url)?;
        if list_models {
            for name in client.list_models().await? {
                println!("{name}");
            }
            return Ok(());
        }

        let model = match model_flag {
            Some(model) => model,
            None => {
                let models = client.list_models().await?;
                prefer_model(&models).ok_or_else(|| {
                    anyhow::anyhow!(
                        "No Ollama chat model is installed. Pull one with `ollama pull llama3.2`."
                    )
                })?
            }
        };

        if demo {
            let samples = [
                (Mode::Grammar, "He do not know how to coding."),
                (Mode::Tone, "I am extremely angry that this project is late!"),
                (
                    Mode::Rewrite,
                    "Due to the fact that there is a storm, we cannot go to the park today.",
                ),
            ];
            for (mode, text) in samples {
                print_result(&client, &model, mode, text).await?;
            }
            return Ok(());
        }

        let mode = args.first().and_then(|value| Mode::parse(value)).ok_or_else(|| {
            anyhow::anyhow!("Expected a mode: grammar, tone, or rewrite. Try `write-it --help`.")
        })?;
        let text = args.get(1).cloned().ok_or_else(|| {
            anyhow::anyhow!("Pass the text to check. Example: write-it grammar \"He go home.\"")
        })?;
        if args.len() > 2 {
            anyhow::bail!("Unexpected extra arguments. Quote the text so it stays one argument.");
        }
        print_result(&client, &model, mode, &text).await
    })
}

async fn print_result(
    client: &OllamaClient,
    model: &str,
    mode: Mode,
    text: &str,
) -> anyhow::Result<()> {
    let result = client.generate(model, text, mode).await?;
    println!("mode: {}", mode.as_str());
    println!("model: {model}");
    println!("tone: {}", result.tone);
    println!("corrected: {}", result.corrected);
    println!("explanation: {}", result.explanation);
    Ok(())
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    if let Some(index) = args.iter().position(|arg| arg == flag) {
        args.remove(index);
        true
    } else {
        false
    }
}

fn take_option(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.remove(index);
    if index < args.len() && !args[index].starts_with("--") {
        Some(args.remove(index))
    } else {
        None
    }
}

fn print_usage() {
    println!(
        "\
WriteIt checks grammar, names the tone, or rewrites a passage with a local Ollama model.

Usage:
  write-it [--url URL] [--model NAME] <grammar|tone|rewrite> \"text\"
  write-it --list-models
  write-it --demo

The desktop app is started with `npm run tauri dev`.
WRITEIT_OLLAMA_URL and WRITEIT_MODEL override the defaults when flags are omitted."
    );
}
