use color_eyre::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures::{FutureExt, StreamExt};
use ratatui::{
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph},
    DefaultTerminal, Frame,
};

use std::{error::Error, time::Duration};

use libp2p::{
    gossipsub, mdns, noise,
    swarm::{NetworkBehaviour, SwarmEvent},
    tcp, yamux, Swarm,
};

#[tokio::main]
async fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;

    let terminal = ratatui::init();
    let result = App::new().run(terminal).await;
    ratatui::restore();
    result
}

#[derive(Debug)]
pub struct App {
    /// Is the application running?
    running: bool,
    // Event stream.
    event_stream: EventStream,
    input: String,
    messages: Vec<String>,
    topic: gossipsub::IdentTopic,
}

#[derive(NetworkBehaviour)]
pub struct ChatBehaviour {
    mdns: mdns::tokio::Behaviour,
    gossipsub: gossipsub::Behaviour,
}

impl App {
    /// Construct a new instance of [`App`].
    pub fn new() -> Self {
        Self {
            running: true,
            event_stream: EventStream::new(),
            input: String::new(),
            messages: vec![],
            topic: gossipsub::IdentTopic::new("chat"),
        }
    }

    /// Run the application's main loop.
    pub async fn run(mut self, mut terminal: DefaultTerminal) -> Result<()> {
        let mut swarm = libp2p::SwarmBuilder::with_new_identity()
            .with_tokio()
            .with_tcp(
                tcp::Config::default(),
                noise::Config::new,
                yamux::Config::default,
            )?
            .with_quic()
            .with_behaviour(|key| {
                Ok(ChatBehaviour {
                    mdns: mdns::tokio::Behaviour::new(
                        mdns::Config::default(),
                        key.public().to_peer_id(),
                    )?,
                    gossipsub: gossipsub::Behaviour::new(
                        gossipsub::MessageAuthenticity::Signed(key.clone()),
                        gossipsub::Config::default(),
                    )?,
                })
            })?
            .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(60)))
            .build();

        // use the gossipsub behaviour to subscribe to "chat"
        swarm.behaviour_mut().gossipsub.subscribe(&self.topic)?;

        swarm.listen_on("/ip4/0.0.0.0/udp/0/quic-v1".parse()?)?;
        swarm.listen_on("/ip4/0.0.0.0/tcp/0".parse()?)?;
        self.running = true;
        while self.running {
            terminal.draw(|frame| self.draw(frame))?;
            self.handle_events(&mut swarm).await?;
        }
        Ok(())
    }

    /// Renders the user interface.
    ///
    /// This is where you add new widgets. See the following resources for more information:
    /// - <https://docs.rs/ratatui/latest/ratatui/widgets/index.html>
    /// - <https://github.com/ratatui/ratatui/tree/master/examples>
    fn draw(&mut self, frame: &mut Frame) {
        let chunks = ratatui::layout::Layout::default()
            .direction(ratatui::layout::Direction::Vertical)
            .margin(2)
            .constraints([
                ratatui::layout::Constraint::Min(1),
                ratatui::layout::Constraint::Length(3),
            ])
            .split(frame.area());

        let message_lines = self
            .messages
            .iter()
            .map(|m| Line::from(m.clone()))
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(message_lines), chunks[0]);

        let input = Paragraph::new(self.input.as_str()).block(Block::bordered().title("Input"));
        frame.render_widget(input, chunks[1]);
    }

    pub async fn handle_events(
        &mut self,
        swarm: &mut Swarm<ChatBehaviour>, // pass in swarm
    ) -> Result<()> {
        let from_event_stream = self.event_stream.next().fuse();

        tokio::select! {
            event = from_event_stream => {
                if let Some(Ok(evt)) = event {
                    if let Event::Key(key) = evt {
                        if key.kind == KeyEventKind::Press {
                            self.on_key_event(key, swarm);
                        }
                    }
                }
            }

            swarm_event = swarm.select_next_some() => {
                match swarm_event {
                    SwarmEvent::NewListenAddr { address, .. } => self.messages.push(format!("Your node is listening on {address}")),

                    SwarmEvent::Behaviour(ChatBehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
                        for (peer_id, multiaddr) in list {
                            self.messages.push(format!("New peer discovered: {peer_id}, listening on {multiaddr}"));
                            swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer_id);
                        }
                    }

                    SwarmEvent::Behaviour(ChatBehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
                        for (peer_id, multiaddr) in list {
                            self.messages.push(format!("Peer has expired: {peer_id}, listening on {multiaddr}"));
                            swarm.behaviour_mut().gossipsub.remove_explicit_peer(&peer_id);
                        }
                    }

                    SwarmEvent::Behaviour(ChatBehaviourEvent::Gossipsub(gossipsub::Event::Message { message, .. })) => {
                        let msg = String::from_utf8_lossy(&message.data).to_string();
                        self.messages.push(format!("Peer: {msg}"));
                    }
                    _ => {}
                }
            }

            _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {
                // Prevent busy waiting
            }
        }

        Ok(())
    }

    fn on_key_event(&mut self, key: KeyEvent, swarm: &mut Swarm<ChatBehaviour>) {
        match (key.modifiers, key.code) {
            (_, KeyCode::Esc | KeyCode::Char('q'))
            | (KeyModifiers::CONTROL, KeyCode::Char('c') | KeyCode::Char('C')) => self.quit(),

            (_, KeyCode::Enter) => {
                if !self.input.trim().is_empty() {
                    let message = self.input.drain(..).collect::<String>();
                    self.messages.push(format!("You: {}", message));

                    if let Err(err) = swarm
                        .behaviour_mut()
                        .gossipsub
                        .publish(self.topic.clone(), message.as_bytes())
                    {
                        self.messages.push(format!("PUBLISH ERROR: {}", err));
                    }
                }
            }

            (_, KeyCode::Backspace) => {
                self.input.pop();
            }

            (_, KeyCode::Char(c)) => {
                self.input.push(c);
            }

            _ => {}
        }
    }

    /// Set running to false to quit the application.
    fn quit(&mut self) {
        self.running = false;
    }
}
