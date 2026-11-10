mod aprs;
mod codes;
mod dmr;
mod geo;
mod odtp;
mod session;
mod vocoder;

fn main() {
    if std::env::args().any(|arg| arg == "--selftest") {
        match vocoder::self_test() {
            Ok(report) => {
                println!("vocoder ok  {report}");
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("vocoder {err}");
                std::process::exit(1);
            }
        }
    }

    let vocoder = match vocoder::Vocoder::load() {
        Ok(vocoder) => {
            match vocoder::Vocoder::version() {
                Ok(version) => println!("vocoder {version}"),
                Err(err) => eprintln!("{err}"),
            }
            Some(vocoder)
        }
        Err(err) => {
            eprintln!("{err}");
            None
        }
    };

    if let Err(err) = session::serve(vocoder) {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
