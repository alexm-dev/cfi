//! CLI entry point for `cfi` (cat-for-images).

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process;

use cfi::{Filter, FitMode, Image, Options, Protocol, Terminal};

const EXIT_FAILURE: i32 = 1;
const INLINE_ROW_MARGIN: u16 = 2;
const MIN_CELLS: u16 = 1;
const NEWLINE: &[u8] = b"\n";

const USAGE: &str = "\
usage: cfi [OPTIONS] <IMAGE>

Options:
  -p, --protocol <kitty|halfblock>  Override detected terminal protocol
  -c, --cols <N>                    Maximum width in terminal cells
  -r, --rows <N>                    Maximum height in terminal cells
      --fit <contain|exact>         Scaling mode (default: contain)
      --fast                        Use fast resampling filter
  -h, --help                        Print help
  -V, --version                     Print version";

struct Cli {
    path: PathBuf,
    protocol: Option<Protocol>,
    cols: Option<u16>,
    rows: Option<u16>,
    fit: FitMode,
    filter: Filter,
}

fn parse_args() -> Result<Option<Cli>, String> {
    let mut args = env::args().skip(1);
    let mut path = None;
    let mut protocol = None;
    let mut cols = None;
    let mut rows = None;
    let mut fit = FitMode::Contain;
    let mut filter = Filter::Quality;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("cfi {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-p" | "--protocol" => {
                let val = args.next().ok_or("missing value for --protocol")?;
                protocol = Some(parse_protocol(&val)?);
            }
            "-c" | "--cols" => {
                let val = args.next().ok_or("missing value for --cols")?;
                cols = Some(parse_u16(&val, "--cols")?);
            }
            "-r" | "--rows" => {
                let val = args.next().ok_or("missing value for --rows")?;
                rows = Some(parse_u16(&val, "--rows")?);
            }
            "--fit" => {
                let val = args.next().ok_or("missing value for --fit")?;
                fit = parse_fit(&val)?;
            }
            "--fast" => filter = Filter::Fast,
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            positional => {
                if path.is_some() {
                    return Err(format!("unexpected argument: {positional}"));
                }
                path = Some(PathBuf::from(positional));
            }
        }
    }

    let path = path.ok_or_else(|| format!("missing image path\n\n{USAGE}"))?;
    Ok(Some(Cli {
        path,
        protocol,
        cols,
        rows,
        fit,
        filter,
    }))
}

fn parse_protocol(s: &str) -> Result<Protocol, String> {
    if s.eq_ignore_ascii_case("kitty") {
        Ok(Protocol::Kitty)
    } else if s.eq_ignore_ascii_case("halfblock") {
        Ok(Protocol::Halfblock)
    } else {
        Err(format!(
            "unsupported protocol: {s} (expected kitty or halfblock)"
        ))
    }
}

fn parse_fit(s: &str) -> Result<FitMode, String> {
    if s.eq_ignore_ascii_case("contain") {
        Ok(FitMode::Contain)
    } else if s.eq_ignore_ascii_case("exact") {
        Ok(FitMode::Exact)
    } else {
        Err(format!("invalid fit mode: {s} (expected contain or exact)"))
    }
}

fn parse_u16(s: &str, flag: &str) -> Result<u16, String> {
    s.parse::<u16>()
        .map_err(|_| format!("invalid number for {flag}: {s}"))
}

fn run(cli: Cli) -> cfi::Result<()> {
    let mut term = Terminal::from_env();
    if let Some(proto) = cli.protocol {
        term = term.with_protocol(proto);
    }

    let (term_cols, term_rows) = term.size_cells();
    let max_cols = cli.cols.unwrap_or(term_cols);
    let max_rows = cli
        .rows
        .unwrap_or_else(|| term_rows.saturating_sub(INLINE_ROW_MARGIN).max(MIN_CELLS));

    let opts = Options::new()
        .with_max_cells(max_cols, max_rows)
        .with_fit(cli.fit)
        .with_filter(cli.filter);

    let img = Image::open(&cli.path)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let id = img.draw(&term, &opts, &mut out)?;

    if id.is_some() {
        out.write_all(NEWLINE)?;
    }
    out.flush()?;
    Ok(())
}

fn main() {
    let cli = match parse_args() {
        Ok(Some(cli)) => cli,
        Ok(None) => return,
        Err(msg) => {
            eprintln!("cfi: {msg}");
            process::exit(EXIT_FAILURE);
        }
    };

    if let Err(err) = run(cli) {
        eprintln!("cfi: {err}");
        process::exit(EXIT_FAILURE);
    }
}
