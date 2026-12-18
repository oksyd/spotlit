use reqx::blocking::{Client, ClientBuilder};

pub(crate) fn client_builder(host: &str) -> ClientBuilder {
    let platform = if cfg!(windows) {
        "Windows NT 10.0; Win64; x64"
    } else {
        "X11; Linux x86_64"
    };
    let ua = format!(
        "Mozilla/5.0 ({platform}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/148.0.0.0 Safari/537.36"
    );
    Client::builder(host)
        .try_default_header("User-Agent", &ua)
        .expect("static Chrome User-Agent is a valid header")
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    #[test]
    fn sends_one_desktop_chrome_user_agent() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let headers: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("user-agent")
                        .then(|| value.trim().to_owned())
                })
                .collect();
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
            headers
        });
        super::client_builder(&host)
            .request_timeout(Duration::from_secs(3))
            .build()
            .unwrap()
            .get("/")
            .send()
            .unwrap();
        let headers = server.join().unwrap();
        let [ua] = headers.as_slice() else {
            panic!("expected exactly one User-Agent: {headers:?}")
        };
        assert!(
            ua.starts_with("Mozilla/5.0 (")
                && ua.contains(" Chrome/")
                && ua.ends_with(" Safari/537.36")
        );
        assert!(!ua.to_ascii_lowercase().contains("spotlit") && !ua.contains("github.com"));
    }
}
