//! A pointer held over one VNC (RFB 3.8) connection to wayvnc. `vncdo`
//! takes a whole gesture up front, so its coordinates are as old as its
//! start; this one lets the driver look at the window between a move and
//! the press, as a hand does.

use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::Duration,
};

const PROTOCOL: &[u8; 12] = b"RFB 003.008\n";
const SECURITY_NONE: u8 = 1;
const POINTER_EVENT: u8 = 5;
const LEFT: u8 = 1;
const WHEEL_UP: u8 = 1 << 3;
const WHEEL_DOWN: u8 = 1 << 4;

pub struct Pointer {
    stream: TcpStream,
    at: (u16, u16),
    buttons: u8,
}

impl Pointer {
    pub fn connect(port: u16) -> io::Result<Pointer> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut version = [0; 12];
        stream.read_exact(&mut version)?;
        stream.write_all(PROTOCOL)?;
        let mut count = [0];
        stream.read_exact(&mut count)?;
        let mut kinds = vec![0; usize::from(count[0])];
        stream.read_exact(&mut kinds)?;
        if !kinds.contains(&SECURITY_NONE) {
            return Err(io::Error::other(format!(
                "the VNC server wants a login ({kinds:?})"
            )));
        }
        stream.write_all(&[SECURITY_NONE])?;
        let mut result = [0; 4];
        stream.read_exact(&mut result)?;
        if result != [0; 4] {
            return Err(io::Error::other("the VNC server refused the connection"));
        }
        // ClientInit (shared), then ServerInit: size, pixel format, name.
        stream.write_all(&[1])?;
        let mut init = [0; 24];
        stream.read_exact(&mut init)?;
        let name = u32::from_be_bytes([init[20], init[21], init[22], init[23]]);
        io::copy(&mut (&mut stream).take(name.into()), &mut io::sink())?;
        Ok(Pointer {
            stream,
            at: (0, 0),
            buttons: 0,
        })
    }

    pub fn move_to(&mut self, (x, y): (i32, i32)) -> io::Result<()> {
        let on_screen = |v: i32| u16::try_from(v).map_err(io::Error::other);
        self.at = (on_screen(x)?, on_screen(y)?);
        self.send()
    }

    /// Presses the left button where the pointer is.
    pub fn press(&mut self) -> io::Result<()> {
        self.buttons = LEFT;
        self.send()
    }

    pub fn release(&mut self) -> io::Result<()> {
        self.buttons = 0;
        self.send()
    }

    /// Turns the wheel one notch.
    pub fn wheel(&mut self, down: bool) -> io::Result<()> {
        self.buttons = if down { WHEEL_DOWN } else { WHEEL_UP };
        self.send()?;
        self.release()
    }

    fn send(&mut self) -> io::Result<()> {
        let (x, y) = (self.at.0.to_be_bytes(), self.at.1.to_be_bytes());
        self.stream
            .write_all(&[POINTER_EVENT, self.buttons, x[0], x[1], y[0], y[1]])
    }
}
