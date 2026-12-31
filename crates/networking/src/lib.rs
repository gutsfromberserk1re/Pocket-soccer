//! Quick match skeleton. No sockets yet: `Transport` is where UDP (or Renet) plugs in.

pub enum ClientMessage { FindQuickMatch, Cancel, Input { tick: u32, move_x: f32, move_y: f32, buttons: u8 } }
pub enum ServerMessage { MatchFound { match_id: u64, team: u8 }, Snapshot { tick: u32, bytes: Vec<u8> }, Result { score: [u32; 2] } }

pub trait Transport {
    fn send(&mut self, message: ClientMessage) -> Result<(), &'static str>;
    fn poll(&mut self) -> Option<ServerMessage>;
}

/// Placeholder until a server exists.
#[derive(Default)]
pub struct Offline;

impl Transport for Offline {
    fn send(&mut self, _: ClientMessage) -> Result<(), &'static str> { Err("SERVER NOT AVAILABLE YET") }
    fn poll(&mut self) -> Option<ServerMessage> { None }
}

#[derive(Default)]
pub struct QuickMatch<T: Transport> { transport: T, pub status: &'static str }

impl<T: Transport> QuickMatch<T> {
    pub fn start(&mut self) {
        self.status = match self.transport.send(ClientMessage::FindQuickMatch) {
            Ok(()) => "SEARCHING",
            Err(reason) => reason,
        };
    }

    pub fn update(&mut self) {
        if let Some(ServerMessage::MatchFound { .. }) = self.transport.poll() { self.status = "MATCH FOUND"; }
    }

    pub fn cancel(&mut self) {
        let _ = self.transport.send(ClientMessage::Cancel);
        self.status = "";
    }
}
