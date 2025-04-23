use crate::chat::{ChatMessage, ChatRoom};
use crate::network::build_swarm;
use crate::{behaviour::ChatBehaviour, network::handle_events};
use color_eyre::Result;
use crossterm::event::{EventStream, KeyCode, KeyEvent, KeyModifiers};
use libp2p::{gossipsub, Swarm};
use ratatui::{
    layout::{Constraint::*, Direction, Layout},
    style::{Color, Style},
    text::Line,
    widgets::{Block, BorderType, Borders, Paragraph},
    DefaultTerminal, Frame,
};

pub struct App {
    pub running: bool,
    pub event_stream: EventStream,
    pub input: String,
    pub username: Option<String>,
    pub chatrooms: Vec<ChatRoom>,
    pub current_room_index: usize,
}

impl App {
    pub fn new() -> Self {
        let default_room = ChatRoom::new("Public");
        Self {
            running: true,
            event_stream: EventStream::new(),
            input: String::new(),
            chatrooms: vec![default_room],
            current_room_index: 0,
            username: None,
        }
    }

    pub fn current_room(&self) -> &ChatRoom {
        &self.chatrooms[self.current_room_index]
    }

    pub fn current_room_mut(&mut self) -> &mut ChatRoom {
        &mut self.chatrooms[self.current_room_index]
    }

    pub async fn run(mut self, mut terminal: DefaultTerminal) -> Result<()> {
        let mut swarm = build_swarm(&self.current_room().topic)?;
        self.running = true;

        while self.running {
            terminal.draw(|f| self.draw(f))?;
            handle_events(&mut self, &mut swarm).await?;
        }
        Ok(())
    }

    pub fn on_key_event(&mut self, key: KeyEvent, swarm: &mut Swarm<ChatBehaviour>) {
        match (key.modifiers, key.code) {
            (_, KeyCode::Enter) => {
                let mut username = String::from("User");
                // Sets the user's username if they do not have one
                if self.username.is_none() {
                    if !self.input.trim().is_empty() {
                        self.username = Some(self.input.drain(..).collect::<String>());
                        username = self.username.clone().unwrap_or_else(|| "User".to_string());
                        self.current_room_mut()
                            .print_message(format!("Welcome, {}!", username));
                    }

                // Sends a message
                } else if !self.input.trim().is_empty() {
                    let content = self.input.drain(..).collect::<String>();
                    let msg = ChatMessage { username, content };
                    self.current_room_mut().send_message(msg, swarm);
                }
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
            .constraints([Percentage(75), Percentage(25)])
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
            .map(|m| Line::from(m.clone()))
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
        let rooms = Paragraph::new(String::from("Public")).block(
            Block::default()
                .title("Chatrooms")
                .title_style(Style::default().fg(Color::Magenta))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded),
        );
        frame.render_widget(rooms, horizontal_chunks[1]);
    }

    pub fn quit(&mut self) {
        self.running = false;
    }
}
