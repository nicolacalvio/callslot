mod aprs;
mod codec2;
mod codes;
mod dmr;
mod geo;
mod m17;
mod m17_voice;
mod odtp;
mod p25;
mod p25_voice;
mod session;
mod usage_log;
mod vocoder;
mod ysf;
mod ysf_air;
mod ysf_voice;

fn main() {
    if std::env::args().any(|arg| arg == "--selftest-codec2") {
        match codec2::self_test() {
            Ok(()) => println!("Codec2 3200 OK"),
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        }
        return;
    }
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

    match vocoder::Vocoder::version() {
        Ok(version) => println!("vocoder {version}"),
        Err(err) => eprintln!("{err}"),
    }

    if let Err(err) = session::serve() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
