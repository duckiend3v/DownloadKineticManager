use clap::{Parser, Subcommand};
use download_engine::{Control, DownloadTask, Engine, Store};
use shared_types::{DownloadConfig, DownloadError as Error};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::PathBuf,
    process::ExitCode,
};
use tokio::sync::watch;

#[derive(Parser)]
#[command(about = "Durable downloads. Press Ctrl+C while running to pause.")]
struct Args {
    #[arg(long)]
    db: PathBuf,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Register and run a new job. Read the HTTP(S) URL from standard input.
    Start {
        id: NonZeroU64,
        path: PathBuf,
        #[arg(long,default_value_t=DownloadConfig::DEFAULT_WORKERS)]
        workers: u16,
        #[arg(long,value_parser=parse_hash)]
        sha256: Option<[u8; 32]>,
    },
    /// Resume a job. Use --renew to read a replacement URL from standard input.
    Resume {
        id: NonZeroU64,
        #[arg(long)]
        renew: bool,
    },
    Cancel {
        id: NonZeroU64,
        #[arg(long)]
        delete: bool,
    },
    /// Reconcile the database and show durable progress.
    List,
}
fn parse_hash(value: &str) -> Result<[u8; 32], String> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected a SHA-256 digest".into());
    }
    let mut digest = [0; 32];
    for (i, b) in digest.iter_mut().enumerate() {
        *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(|_| "invalid hex")?;
    }
    Ok(digest)
}
async fn execute(args: Args, url: Option<String>) -> Result<(), Error> {
    let jobs = Store::open(args.db).await?;
    let id = match args.command {
        Action::List => {
            println!(
                "{}",
                serde_json::to_string(&jobs.list().await?)
                    .map_err(|_| Error::Storage("job list"))?
            );
            return Ok(());
        }
        Action::Cancel { id, delete } => return jobs.cancel(id.get(), delete).await,
        Action::Start {
            id,
            path,
            workers,
            sha256,
        } => {
            let max_segments = NonZeroU16::new(workers).ok_or(Error::InvalidWorkers)?;
            let task = DownloadTask::new(
                id,
                url.as_deref().ok_or(Error::UrlRequired)?,
                path,
                DownloadConfig {
                    max_segments,
                    ..Default::default()
                },
            )?;
            jobs.insert(&task, sha256, 10).await?;
            id
        }
        Action::Resume { id, .. } => id,
    };
    let control = Control::default();
    let engine = Engine::default();
    let (tx, mut rx) = watch::channel(None);
    let run = jobs.run(&engine, id.get(), url, control.clone(), tx);
    tokio::pin!(run);
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(500));
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let result = loop {
        tokio::select! {
            r=&mut run=>break r,
            _=&mut interrupt=>{control.pause();break run.await}
            _=timer.tick()=>{let p=*rx.borrow_and_update();if let Some(p)=p{eprintln!("written {}",p.bytes.written());}}
        }
    };
    match result {
        Ok(r) => println!(
            "completed {} {:x}",
            id,
            sha2::digest::Output::<sha2::Sha256>::from(r.sha256)
        ),
        Err(Error::Paused) => println!("paused {id}"),
        Err(e) => return Err(e),
    }
    Ok(())
}
fn main() -> ExitCode {
    let args = Args::parse();
    let url = if matches!(
        args.command,
        Action::Start { .. } | Action::Resume { renew: true, .. }
    ) {
        let mut value = String::new();
        if std::io::stdin().read_line(&mut value).is_err() {
            return ExitCode::FAILURE;
        }
        Some(value.trim().to_owned())
    } else {
        None
    };
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    match rt.block_on(execute(args, url)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn digest_requires_hex_digits_in_every_position() {
        assert_eq!(super::parse_hash(&"Af".repeat(32)), Ok([0xaf; 32]));
        assert!(super::parse_hash(&"+f".repeat(32)).is_err());
    }
}
