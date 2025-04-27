use crate::behaviour::FileResponse;
use crate::chat::{ChatMessage, ChatRoom};
use crate::network::build_swarm;
use crate::{behaviour::ChatBehaviour, network::handle_events};
use color_eyre::Result;
use crossterm::event::{EventStream, KeyCode, KeyEvent, KeyModifiers};
use libp2p::kad::{Record, RecordKey};
use libp2p::{request_response, PeerId, Swarm};
use ratatui::{
    layout::{Constraint::*, Direction, Layout},
    style::{Color, Style},
    text::Line,
    widgets::{Block, BorderType, Borders, Paragraph},
    DefaultTerminal, Frame,
};
use tokio::fs::File;
use tokio::io::AsyncReadExt;

/// The App class that handles the running of the program
pub struct App {
    pub running: bool,
    pub event_stream: EventStream,
    pub input: String,
    pub username: Option<String>,
    pub chatrooms: Vec<ChatRoom>,
    pub current_room_index: usize,
    pub pending_new_chatroom: Option<String>,
    pub pending_dm: Option<(String, ChatMessage)>, // to_username, message
    pub pending_file_request: Option<(String, String)>, // username, filename -> You have requested a file
    pub file_request_sent: bool,
    pub file_requested: Option<(String, request_response::ResponseChannel<FileResponse>)>, // filename, channel -> Another user has
                                                                                           // requested a file from you
}

impl App {
    /// Creates a new App instance
    pub fn new() -> Self {
        let default_room = ChatRoom::new("Public");
        Self {
            running: true,
            event_stream: EventStream::new(),
            input: String::new(),
            chatrooms: vec![default_room],
            current_room_index: 0,
            username: None,
            pending_new_chatroom: None,
            pending_file_request: None,
            file_request_sent: false,
            pending_dm: None,
            file_requested: None,
        }
    }

    /// Returns a reference to the current chatroom
    pub fn current_room(&self) -> &ChatRoom {
        &self.chatrooms[self.current_room_index]
    }

    /// Returns a mutable reference to the current chatroom
    pub fn current_room_mut(&mut self) -> &mut ChatRoom {
        &mut self.chatrooms[self.current_room_index]
    }

    pub fn generate_discriminator(&self, peer_id: &PeerId) -> String {
        let peer_str = peer_id.to_base58();
        let len = peer_str.len();
        peer_str[(len - 4)..].to_string()
    }

    /// Takes in the current text input and sets the user's username
    /// Creates a record of peer_id:username and puts it in the Kademlia DHT
    pub fn set_username(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        if !self.input.trim().is_empty() {
            let base = self.input.drain(..).collect::<String>().trim().to_string();
            let discriminator = self.generate_discriminator(swarm.local_peer_id());
            let full_username = format!("{}#{}", base, discriminator);

            self.username = Some(full_username.clone());
            self.current_room_mut()
                .log(format!("Welcome, {}!", full_username));

            let key = RecordKey::new(&format!("username:{}", full_username));
            let value = serde_cbor::to_vec(&swarm.local_peer_id().to_bytes()).unwrap();
            let record = Record {
                key,
                value,
                publisher: None,
                expires: None,
            };

            if let Err(e) = swarm
                .behaviour_mut()
                .kademlia
                .put_record(record, libp2p::kad::Quorum::One)
            {
                self.current_room_mut()
                    .log(format!("Failed to publish username to DHT: {e}"));
            }
        }
    }

    /// Takes in a chatroom name and swaps the current room to this room if the client has
    /// it stored, otherwise makes a request to the DHT for the room.
    pub fn join_room(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        let room = self
            .input
            .drain(..)
            .collect::<String>()
            .trim_start_matches("/join ")
            .to_string();
        if let Some(room_index) = self.chatrooms.iter().position(|r| r.name == room) {
            self.current_room_index = room_index;
        } else {
            let key = RecordKey::new(&format!("chatroom:{room}"));
            swarm.behaviour_mut().kademlia.get_record(key);
        }
    }

    /// Creates a new room locally and joins the room. Creates a new record of the chatroom
    /// and puts it in the DHT
    pub fn create_room(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        let room = self
            .input
            .drain(..)
            .collect::<String>()
            .trim_start_matches("/create ")
            .to_string();
        if self.chatrooms.iter().any(|r| r.name == room) {
            self.current_room_mut().log(format!(
                "Room \"{room}\" already exists. Use \"/join {room}\" to switch to it."
            ));
        } else {
            self.pending_new_chatroom = Some(room.clone());
            let key = RecordKey::new(&format!("chatroom:{room}"));
            swarm.behaviour_mut().kademlia.get_record(key);
        }
    }

    /// Checks that the command is properly formatted and then requests the username from DHT
    /// to ensure it exists, after which the network code will attempt to send the file.
    pub fn request_file(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        let args = self
            .input
            .drain(..)
            .collect::<String>()
            .trim_start_matches("/request ")
            .split(" ")
            .map(|r| r.to_string())
            .collect::<Vec<String>>();
        if args.len() != 2 {
            self.current_room_mut()
                .log("Usage: \"/request <username> <filename>\"".into());
            return;
        }

        self.file_request_sent = false;
        self.pending_file_request = Some((args[0].clone(), args[1].clone()));
        let key = RecordKey::new(&format!("username:{}", &args[0]));
        swarm.behaviour_mut().kademlia.get_record(key);
    }

    /// Attempts to send a direct message
    pub fn send_direct_message(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        let input = self.input.drain(..).collect::<String>();
        let rest = input.trim_start_matches("/dm ").trim();

        if let Some((username, message)) = rest.split_once(' ') {
            self.pending_dm = Some((
                username.into(),
                ChatMessage {
                    username: self.username.clone().unwrap(),
                    content: message.into(),
                },
            ));
            let key = RecordKey::new(&format!("username:{}", username));
            swarm.behaviour_mut().kademlia.get_record(key);
        } else {
            self.current_room_mut()
                .log("Usage: /dm <username> <message>".into());
        }
    }

    pub async fn send_file(&mut self, swarm: &mut Swarm<ChatBehaviour>) -> Result<()> {
        let Some((filename, channel)) = self.file_requested.take() else {
            self.current_room_mut()
                .log("No pending file request".into());
            return Ok(());
        };

        let file_bytes = match File::open(&filename).await {
            Ok(mut file) => {
                let mut buffer = Vec::new();
                match file.read_to_end(&mut buffer).await {
                    Ok(_) => {
                        self.current_room_mut().log("File sent".into());
                        buffer
                    }
                    Err(e) => {
                        self.current_room_mut()
                            .log(format!("Failed to read file \"{filename}\": {e}"));
                        vec![]
                    }
                }
            }
            Err(_) => {
                self.current_room_mut()
                    .log(format!("Cannot find file \"{filename}\""));
                vec![]
            }
        };
        swarm
            .behaviour_mut()
            .file_request_response
            .send_response(channel, FileResponse(file_bytes))
            .unwrap();

        Ok(())
    }

    /// Loops to draw the UI and handle events
    pub async fn run(mut self, mut terminal: DefaultTerminal) -> Result<()> {
        let mut swarm = build_swarm(&self.current_room().topic)?;
        self.running = true;

        while self.running {
            terminal.draw(|f| self.draw(f))?;
            handle_events(&mut self, &mut swarm).await?;
        }
        Ok(())
    }

    /// Handles user key inputs.
    pub async fn on_key_event(&mut self, key: KeyEvent, swarm: &mut Swarm<ChatBehaviour>) {
        match (key.modifiers, key.code) {
            (_, KeyCode::Enter) => {
                let _ = self.handle_command(swarm).await;
            }

            (_, KeyCode::Backspace) => {
                self.input.pop();
            }

            (_, KeyCode::Esc) | (KeyModifiers::CONTROL, KeyCode::Char('c')) => {
                self.quit();
            }

            (_, KeyCode::Char(c)) => {
                self.input.push(c);
            }

            _ => {}
        }
    }

    /// Handles commands that the user submits.
    pub async fn handle_command(&mut self, swarm: &mut Swarm<ChatBehaviour>) {
        // Sets the user's username if they do not have one
        if self.username.is_none() {
            self.set_username(swarm);
        } else if !self.input.trim().is_empty() {
            // Create a chatroom
            if self.input.starts_with("/create") {
                self.create_room(swarm);
            }
            // Join a chatroom
            else if self.input.starts_with("/join") {
                self.join_room(swarm);
            }
            // Request a file
            else if self.input.starts_with("/request") {
                self.request_file(swarm);
            }
            // Send a direct message to another user
            else if self.input.starts_with("/dm") {
                self.send_direct_message(swarm);
            }
            // Send a requested file
            else if self.input.starts_with("/send") {
                let _ = self.send_file(swarm).await;
                self.input = "".into();
            }
            // Remove file request
            else if self.input.starts_with("/deny") {
                self.input = "".into();
                self.file_requested = None;
                self.current_room_mut().log("File request denied".into());
            }
            // Sends a message
            else {
                let content = self.input.drain(..).collect::<String>().trim().to_string();
                let msg = ChatMessage {
                    username: self.username.clone().unwrap(),
                    content,
                };
                self.current_room_mut().send_message(msg, swarm);
            }
        }
    }

    /// Draws the program UI.
    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();

        // Popup if the user has not yet got a name
        if self.username.is_none() {
            let popup = Paragraph::new(format!("Enter your name: {}", self.input)).block(
                Block::default()
                    .title("Welcome")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded),
            );
            let popup_area = ratatui::layout::Rect {
                x: area.width / 4,
                y: area.height / 3,
                width: area.width / 2,
                height: 5,
            };
            frame.render_widget(popup, popup_area);
            return;
        }

        // Split horizontally: left for chat+input, right for chatrooms
        let horizontal_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Percentage(80), Percentage(20)])
            .split(frame.area());

        // Split the left column vertically: chat above, input below
        let left_column_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Min(1), Length(3)])
            .split(horizontal_chunks[0]);

        // Chat area
        let scroll = if self.current_room().messages.len() as u16 + 2 > left_column_chunks[0].height
        {
            self.current_room().messages.len() as u16 + 2 - left_column_chunks[0].height
        } else {
            0
        };

        let message_lines = self
            .current_room()
            .messages
            .iter()
            .map(|m| {
                Line::from(vec![
                    ratatui::text::Span::raw("["),
                    ratatui::text::Span::styled(
                        m.username.to_string(),
                        Style::default().fg(Color::Green),
                    ),
                    ratatui::text::Span::raw("] "),
                    ratatui::text::Span::raw(&m.content),
                ])
            })
            .collect::<Vec<_>>();

        let chat = Paragraph::new(message_lines)
            .block(
                Block::default()
                    .title("Chat")
                    .title_style(Style::default().fg(Color::Magenta))
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded),
            )
            .scroll((scroll, 0));
        frame.render_widget(chat, left_column_chunks[0]);

        // Input box
        let input = Paragraph::new(self.input.as_str()).block(
            Block::default()
                .title("Input")
                .title_style(Style::default().fg(Color::Magenta))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded),
        );
        frame.render_widget(input, left_column_chunks[1]);

        // Chat rooms
        let rooms_lines = self
            .chatrooms
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if i == self.current_room_index {
                    Line::styled(r.name.clone(), Style::default().fg(Color::Cyan))
                } else {
                    Line::from(r.name.clone())
                }
            })
            .collect::<Vec<_>>();

        let rooms = Paragraph::new(rooms_lines).block(
            Block::default()
                .title("Chatrooms")
                .title_style(Style::default().fg(Color::Magenta))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded),
        );
        frame.render_widget(rooms, horizontal_chunks[1]);
    }

    /// Stops the application
    pub fn quit(&mut self) {
        self.running = false;
    }
}
