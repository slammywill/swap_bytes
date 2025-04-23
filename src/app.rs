use crate::message::ChatMessage;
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
    pub messages: Vec<String>,
    pub topic: gossipsub::IdentTopic,
    pub username: Option<String>,
}

impl App {
    pub fn new() -> Self {
        Self {
            running: true,
            event_stream: EventStream::new(),
            input: String::new(),
            messages: vec![],
            topic: gossipsub::IdentTopic::new("chat"),
            username: None,
        }
    }

    pub async fn run(mut self, mut terminal: DefaultTerminal) -> Result<()> {
        let mut swarm = build_swarm(&self.topic)?;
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
                // Sets the user's username if they do not have one
                if self.username.is_none() {
                    if !self.input.trim().is_empty() {
                        self.username = Some(self.input.drain(..).collect::<String>());
                        self.messages
                            .push(format!("Welcome, {}!", self.username.as_ref().unwrap()));
                    }
                // Sends a message
                } else if !self.input.trim().is_empty() {
                    let content = self.input.drain(..).collect::<String>();
                    let username = self.username.clone().unwrap_or_else(|| "User".to_string());

                    // Sends message to other users
                    let msg = ChatMessage { username, content };
                    self.send_message(msg, swarm);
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

    pub fn send_message(&mut self, msg: ChatMessage, swarm: &mut Swarm<ChatBehaviour>) {
        // Prints to personal terminal
        self.messages
            .push(format!("{}: {}", msg.username, msg.content));

        // Send message to other users
        match serde_cbor::to_vec(&msg) {
            Ok(encoded) => {
                if let Err(err) = swarm
                    .behaviour_mut()
                    .gossipsub
                    .publish(self.topic.clone(), encoded)
                {
                    self.messages.push(format!("PUBLISH ERROR: {}", err));
                }
            }
            Err(err) => {
                self.messages.push(format!("CBOR ENCODE ERROR: {}", err));
            }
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

        // Split horizontally: left for chat+input, right for sidebar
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
        let scroll = if self.messages.len() as u16 + 2 > left_column_chunks[0].height {
            self.messages.len() as u16 + 2 - left_column_chunks[0].height
        } else {
            0
        };

        let message_lines = self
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
