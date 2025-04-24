use libp2p::{
    gossipsub,
    kad::{self, store::MemoryStore},
    mdns,
    swarm::NetworkBehaviour,
};

#[derive(NetworkBehaviour)]
pub struct ChatBehaviour {
    pub mdns: mdns::tokio::Behaviour,
    pub gossipsub: gossipsub::Behaviour,
    pub kademlia: kad::Behaviour<MemoryStore>,
}
