#![windows_subsystem = "windows"]

use std::{
    env,
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    process::Command,
    time::Duration,
};

const INSTANCE_PORT: u16 = 19876;
const ACK: &[u8] = b"XMS_WINDOW_SHOWN\n";

fn wake() -> io::Result<()> {
    let address = SocketAddr::from(([127, 0, 0, 1], INSTANCE_PORT));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(70))?;
    stream.set_write_timeout(Some(Duration::from_millis(100)))?;
    stream.set_read_timeout(Some(Duration::from_millis(350)))?;
    stream.write_all(br#"{"show":true,"acknowledge":true}"#)?;
    stream.shutdown(Shutdown::Write)?;
    let mut reply = [0; ACK.len()];
    stream.read_exact(&mut reply)?;
    if reply != ACK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected launcher reply",
        ));
    }
    Ok(())
}

fn launch() -> io::Result<()> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.is_empty() && wake().is_ok() {
        return Ok(());
    }
    let path = env::current_exe()?.with_file_name("finance-assistant.exe");
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("找不到软件目录"))?;
    Command::new(&path)
        .current_dir(folder)
        .args(arguments)
        .spawn()?;
    Ok(())
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(window: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
}

fn main() {
    if let Err(error) = launch() {
        let message: Vec<_> = format!("打不开财务小秘书。请解压完整便携包后再试。\n\n{error}\0")
            .encode_utf16()
            .collect();
        let title: Vec<_> = "财务小秘书\0".encode_utf16().collect();
        unsafe { MessageBoxW(0, message.as_ptr(), title.as_ptr(), 0x10) };
    }
}
