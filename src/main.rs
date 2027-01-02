//! CLI entry point for `cfi` (cat-for-images).

use std::borrow::Cow;
use std::env;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process;

use cfi::{Error, Filter, FitMode, Image, Options, Protocol, Rect, Terminal};

const EXIT_FAILURE: i32 = 1;
const INLINE_ROW_MARGIN: u16 = 2;
const MIN_CELLS: u16 = 1;
const NEWLINE: &[u8] = b"\n";
const STDIN_ARG: &str = "-";
const END_OF_OPTS: &str = "--";
const SINGLE_INPUT: usize = 1;
const AREA_SEP: char = ',';
const AREA_PARTS: usize = 4;
const CELL_PX_SEP: &[char] = &['x', 'X'];

const USAGE: &str = "\
usage: cfi [OPTIONS] [--] [IMAGE...]
       cfi --detect [-p <PROTOCOL>]

Reads from stdin when no IMAGE is given (piped) or when IMAGE is '-'.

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

#[derive(Debug, PartialEq, Eq)]
enum Input {
    Stdin,
    File(PathBuf),
}

impl Input {
    fn load(&self) -> cfi::Result<Image> {
        match self {
            Self::Stdin => {
                let mut bytes = Vec::new();
                io::stdin().lock().read_to_end(&mut bytes)?;
                Image::from_bytes(&bytes)
            }
            Self::File(path) => Image::open(path),
        }
    }

    fn label(&self) -> Cow<'_, str> {
        match self {
            Self::Stdin => Cow::Borrowed(STDIN_ARG),
            Self::File(path) => path.to_string_lossy(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Detect(Option<Protocol>),
    Draw(Cli),
    Help,
    Version,
}

#[derive(Debug, PartialEq, Eq)]
struct Cli {
    inputs: Vec<Input>,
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

fn parse_args() -> Result<Action, String> {
    parse_args_from(env::args_os().skip(1), io::stdin().is_terminal())
}

fn parse_args_from<I>(args: I, stdin_is_tty: bool) -> Result<Action, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let mut inputs = Vec::new();
    let mut saw_stdin = false;
    let mut end_of_opts = false;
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
        if end_of_opts {
            push_input(&mut inputs, &mut saw_stdin, arg)?;
            continue;
        }

        if let Some(s) = arg.to_str() {
            match s {
                "-h" | "--help" => return Ok(Action::Help),
                "-V" | "--version" => return Ok(Action::Version),
                END_OF_OPTS => {
                    end_of_opts = true;
                    continue;
                }
                STDIN_ARG => {
                    push_input(&mut inputs, &mut saw_stdin, arg)?;
                    continue;
                }
                "-p" | "--protocol" => {
                    let val = next_str(&mut args, "--protocol")?;
                    protocol = Some(parse_protocol(&val)?);
                    continue;
                }
                "-c" | "--cols" => {
                    let val = next_str(&mut args, "--cols")?;
                    cols = Some(parse_u16(&val, "--cols")?);
                    continue;
                }
                "-r" | "--rows" => {
                    let val = next_str(&mut args, "--rows")?;
                    rows = Some(parse_u16(&val, "--rows")?);
                    continue;
                }
                "-a" | "--area" => {
                    let val = next_str(&mut args, "--area")?;
                    area = Some(parse_area(&val)?);
                    continue;
                }
                "--cell-px" => {
                    let val = next_str(&mut args, "--cell-px")?;
                    cell_px = Some(parse_cell_px(&val)?);
                    continue;
                }
                "--id" => {
                    let val = next_str(&mut args, "--id")?;
                    id = Some(parse_id(&val)?);
                    continue;
                }
                "--fit" => {
                    let val = next_str(&mut args, "--fit")?;
                    fit = parse_fit(&val)?;
                    continue;
                }
                "--fast" => {
                    filter = Filter::Fast;
                    continue;
                }
                "--no-compress" => {
                    compress = false;
                    continue;
                }
                "--detect" => {
                    detect = true;
                    continue;
                }
                flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
                _ => {}
            }
        }

        inputs.push(Input::File(PathBuf::from(arg)));
    }

    if detect {
        return Ok(Action::Detect(protocol));
    }

    if area.is_some() && (cols.is_some() || rows.is_some()) {
        return Err("cannot combine --area with --cols or --rows".to_string());
    }

    if inputs.is_empty() {
        if stdin_is_tty {
            return Err(format!("missing image path\n\n{USAGE}"));
        }
        inputs.push(Input::Stdin);
    }

    if inputs.len() > SINGLE_INPUT {
        if area.is_some() {
            return Err("cannot use --area with multiple images".to_string());
        }
        if id.is_some() {
            return Err("cannot use --id with multiple images".to_string());
        }
    }

    Ok(Action::Draw(Cli {
        inputs,
        protocol,
        cols,
        rows,
        area,
        cell_px,
        id,
        fit,
        filter,
        compress,
    }))
}

fn push_input(inputs: &mut Vec<Input>, saw_stdin: &mut bool, arg: OsString) -> Result<(), String> {
    if arg == STDIN_ARG {
        if *saw_stdin {
            return Err("stdin (-) can only be read once".to_string());
        }
        *saw_stdin = true;
        inputs.push(Input::Stdin);
    } else {
        inputs.push(Input::File(PathBuf::from(arg)));
    }
    Ok(())
}

fn next_str(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<String, String> {
    let val = args
        .next()
        .ok_or_else(|| format!("missing value for {flag}"))?;
    val.into_string()
        .map_err(|_| format!("invalid UTF-8 for {flag}"))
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

fn run(cli: Cli) -> cfi::Result<bool> {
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

    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut all_ok = true;

    for input in &cli.inputs {
        let img = match input.load() {
            Ok(img) => img,
            Err(err) => {
                eprintln!("cfi: {}: {err}", input.label());
                all_ok = false;
                continue;
            }
        };

        if let Err(err) = draw_one(&img, &term, &opts, positioned, &mut out) {
            if matches!(&err, Error::Io(e) if e.kind() == io::ErrorKind::BrokenPipe) {
                return Err(err);
            }
            eprintln!("cfi: {}: {err}", input.label());
            all_ok = false;
        }
    }

    Ok(all_ok)
}

fn draw_one(
    img: &Image,
    term: &Terminal,
    opts: &Options,
    positioned: bool,
    out: &mut impl Write,
) -> cfi::Result<()> {
    img.draw(term, opts, out)?;
    if !positioned {
        out.write_all(NEWLINE)?;
    }
    out.flush()?;
    Ok(())
}

fn main() {
    let action = match parse_args() {
        Ok(action) => action,
        Err(msg) => {
            eprintln!("cfi: {msg}");
            process::exit(EXIT_FAILURE);
        }
    };

    match action {
        Action::Help => println!("{USAGE}"),
        Action::Version => println!("cfi {}", env!("CARGO_PKG_VERSION")),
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
        Action::Draw(cli) => match run(cli) {
            Ok(true) => {}
            Ok(false) => process::exit(EXIT_FAILURE),
            Err(err) => {
                eprintln!("cfi: {err}");
                process::exit(EXIT_FAILURE);
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str], stdin_is_tty: bool) -> Result<Action, String> {
        parse_args_from(args.iter().map(OsString::from), stdin_is_tty)
    }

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

    #[test]
    fn parses_multiple_files_and_stdin() {
        let Action::Draw(cli) = parse(&["a.png", "-", "b.jpg"], true).unwrap() else {
            panic!("expected draw action");
        };
        assert_eq!(
            cli.inputs,
            vec![
                Input::File(PathBuf::from("a.png")),
                Input::Stdin,
                Input::File(PathBuf::from("b.jpg")),
            ]
        );

        let Action::Draw(piped) = parse(&[], false).unwrap() else {
            panic!("expected draw action");
        };
        assert_eq!(piped.inputs, vec![Input::Stdin]);

        assert!(parse(&[], true).is_err());

        let Action::Draw(dashed) = parse(&["--", "-weird.png", "-"], true).unwrap() else {
            panic!("expected draw action");
        };
        assert_eq!(
            dashed.inputs,
            vec![Input::File(PathBuf::from("-weird.png")), Input::Stdin]
        );
    }

    #[test]
    fn rejects_invalid_multi_input_combinations() {
        assert!(parse(&["-", "a.png", "-"], true).is_err());
        assert!(parse(&["--area", "0,0,10,10", "a.png", "b.png"], true).is_err());
        assert!(parse(&["--id", "7", "a.png", "b.png"], true).is_err());
        assert_eq!(parse(&["--detect"], false).unwrap(), Action::Detect(None));
    }
}
