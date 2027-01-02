//! CLI entry point for `cfi` (cat-for-images).

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process;

use cfi::{Error, Filter, FitMode, Image, Options, Protocol, Rect, Terminal};

const EXIT_FAILURE: i32 = 1;
const INLINE_ROW_MARGIN: u16 = 2;
const MIN_CELLS: u16 = 1;
const NEWLINE: &[u8] = b"\n";
const AREA_SEP: char = ',';
const AREA_PARTS: usize = 4;
const CELL_PX_SEP: &[char] = &['x', 'X'];

const USAGE: &str = "\
usage: cfi [OPTIONS] <IMAGE>
       cfi --detect [-p <PROTOCOL>]

Options:
  -p, --protocol <kitty|sixel|iterm2> Override detected terminal protocol
  -c, --cols <N>                      Maximum width in terminal cells
  -r, --rows <N>                      Maximum height in terminal cells
  -a, --area <X,Y,COLS,ROWS>          Position inside cell rectangle (no trailing newline)
      --cell-px <WxH>                 Override terminal cell size in pixels
      --id <N>                        Explicit non-zero protocol image ID
      --fit <contain|exact>           Scaling mode (default: contain)
      --fast                          Use fast resampling filter
      --no-compress                   Disable protocol payload compression
      --detect                        Print detected protocol and exit
  -h, --help                          Print help
  -V, --version                       Print version";

enum Action {
    Detect(Option<Protocol>),
    Draw(Cli),
}

struct Cli {
    path: PathBuf,
    protocol: Option<Protocol>,
    cols: Option<u16>,
    rows: Option<u16>,
    area: Option<Rect>,
    cell_px: Option<(u16, u16)>,
    id: Option<u32>,
    fit: FitMode,
    filter: Filter,
    compress: bool,
}

fn parse_args() -> Result<Option<Action>, String> {
    let mut args = env::args().skip(1);
    let mut path = None;
    let mut protocol = None;
    let mut cols = None;
    let mut rows = None;
    let mut area = None;
    let mut cell_px = None;
    let mut id = None;
    let mut fit = FitMode::Contain;
    let mut filter = Filter::Quality;
    let mut compress = true;
    let mut detect = false;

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
            "-a" | "--area" => {
                let val = args.next().ok_or("missing value for --area")?;
                area = Some(parse_area(&val)?);
            }
            "--cell-px" => {
                let val = args.next().ok_or("missing value for --cell-px")?;
                cell_px = Some(parse_cell_px(&val)?);
            }
            "--id" => {
                let val = args.next().ok_or("missing value for --id")?;
                id = Some(parse_id(&val)?);
            }
            "--fit" => {
                let val = args.next().ok_or("missing value for --fit")?;
                fit = parse_fit(&val)?;
            }
            "--fast" => filter = Filter::Fast,
            "--no-compress" => compress = false,
            "--detect" => detect = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            positional => {
                if path.is_some() {
                    return Err(format!("unexpected argument: {positional}"));
                }
                path = Some(PathBuf::from(positional));
            }
        }
    }

    if detect {
        return Ok(Some(Action::Detect(protocol)));
    }

    if area.is_some() && (cols.is_some() || rows.is_some()) {
        return Err("cannot combine --area with --cols or --rows".to_string());
    }

    let path = path.ok_or_else(|| format!("missing image path\n\n{USAGE}"))?;
    Ok(Some(Action::Draw(Cli {
        path,
        protocol,
        cols,
        rows,
        area,
        cell_px,
        id,
        fit,
        filter,
        compress,
    })))
}

fn parse_protocol(s: &str) -> Result<Protocol, String> {
    Protocol::from_name(s)
        .ok_or_else(|| format!("unsupported protocol: {s} (expected kitty, iterm2, or sixel)"))
}

fn parse_fit(s: &str) -> Result<FitMode, String> {
    match s.to_ascii_lowercase().as_str() {
        "contain" => Ok(FitMode::Contain),
        "exact" => Ok(FitMode::Exact),
        _ => Err(format!("invalid fit mode: {s} (expected contain or exact)")),
    }
}

fn parse_u16(s: &str, flag: &str) -> Result<u16, String> {
    s.parse::<u16>()
        .map_err(|_| format!("invalid number for {flag}: {s}"))
}

fn parse_id(s: &str) -> Result<u32, String> {
    let id = s
        .parse::<u32>()
        .map_err(|_| format!("invalid number for --id: {s}"))?;
    if id == 0 {
        return Err("--id must be greater than 0".to_string());
    }
    Ok(id)
}

fn parse_area(s: &str) -> Result<Rect, String> {
    let mut parts = s.split(AREA_SEP);
    let mut nums = [0u16; AREA_PARTS];
    for slot in &mut nums {
        let raw = parts
            .next()
            .ok_or_else(|| format!("invalid --area: {s} (expected X,Y,COLS,ROWS)"))?;
        *slot = parse_u16(raw, "--area")?;
    }
    if parts.next().is_some() {
        return Err(format!("invalid --area: {s} (expected X,Y,COLS,ROWS)"));
    }
    Ok(Rect::new(nums[0], nums[1], nums[2], nums[3]))
}

fn parse_cell_px(s: &str) -> Result<(u16, u16), String> {
    let (w, h) = s
        .split_once(CELL_PX_SEP)
        .ok_or_else(|| format!("invalid --cell-px: {s} (expected WxH)"))?;
    Ok((parse_u16(w, "--cell-px")?, parse_u16(h, "--cell-px")?))
}

fn run(cli: Cli) -> cfi::Result<()> {
    let mut term = Terminal::from_env();
    if let Some(proto) = cli.protocol {
        term = term.with_protocol(proto);
    }
    if term.protocol().is_none() {
        return Err(Error::UnsupportedTerminal);
    }
    if let Some((w, h)) = cli.cell_px {
        term = term.with_cell_px(w, h);
    }

    let mut opts = Options::new()
        .with_fit(cli.fit)
        .with_filter(cli.filter)
        .with_compression(cli.compress);
    if let Some(id) = cli.id {
        opts = opts.with_id(id);
    }

    let positioned = cli.area.is_some();
    if let Some(area) = cli.area {
        opts = opts.with_area(area);
    } else {
        let (term_cols, term_rows) = term.size_cells();
        let max_cols = cli.cols.unwrap_or(term_cols);
        let max_rows = cli
            .rows
            .unwrap_or_else(|| term_rows.saturating_sub(INLINE_ROW_MARGIN).max(MIN_CELLS));
        opts = opts.with_max_cells(max_cols, max_rows);
    }

    let img = Image::open(&cli.path)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();

    img.draw(&term, &opts, &mut out)?;
    if !positioned {
        out.write_all(NEWLINE)?;
    }
    out.flush()?;
    Ok(())
}

fn main() {
    let action = match parse_args() {
        Ok(Some(action)) => action,
        Ok(None) => return,
        Err(msg) => {
            eprintln!("cfi: {msg}");
            process::exit(EXIT_FAILURE);
        }
    };

    match action {
        Action::Detect(override_proto) => {
            let mut term = Terminal::from_env();
            if let Some(proto) = override_proto {
                term = term.with_protocol(proto);
            }
            match term.protocol() {
                Some(proto) => println!("{proto}"),
                None => process::exit(EXIT_FAILURE),
            }
        }
        Action::Draw(cli) => {
            if let Err(err) = run(cli) {
                eprintln!("cfi: {err}");
                process::exit(EXIT_FAILURE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_area_and_cell_px_and_id() {
        assert_eq!(parse_area("2,3,40,20").unwrap(), Rect::new(2, 3, 40, 20));
        assert!(parse_area("2,3,40").is_err());
        assert!(parse_area("2,3,40,20,1").is_err());

        assert_eq!(parse_cell_px("10x20").unwrap(), (10, 20));
        assert_eq!(parse_cell_px("8X16").unwrap(), (8, 16));
        assert!(parse_cell_px("10,20").is_err());

        assert_eq!(parse_id("42").unwrap(), 42);
        assert!(parse_id("0").is_err());
    }
}
