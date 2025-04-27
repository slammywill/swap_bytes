# Swapbytes
Swapbytes is a peer to peer messaging and filesharing application, using a TUI interface.
It uses libp2p for p2p networking and ratatui for the interface.
Swapbytes has support for public and direct messaging, multiple chatrooms and filesharing.

## Requirements
To build and run this project, you must have Rust and cargo installed.

## Build + Run
1. First clone this repository: `git clone git@eng-git.canterbury.ac.nz:swi126/swap-bytes.git`
2. Navigate to this directory: `cd swap-bytes`
3. Run the application: `cargo run`

It is reccommended to have at least two users/instances running the application at once to enable the p2p functionality to work correctly.


## Usage
**Messaging:** To message all other users in the chatroom, simply type out the message and press enter, e.g: `Hello, World!`

**Direct Messaging:** To direct message another user, use the following command: `/dm <username> <message>`. E.g: `/dm sam#1234 Hi, Sam!`.

**Create Chatroom:** To create a new chatroom, use the following command: `/create <roomName>`. The new chatroom will show up on the sidebar. E.g: `/create Coding Discussion`. The user can then tell others in the chatroom about the new room to join, or dm users if they want to keep it private.

**Join Chatroom:** To join an existing chatroom, use the following command: `/join <roomName>`. Note that your current chatroom is highlighted in the chatrooms list in the UI. E.g `/join Coding Discussion`.

**Request File:** To request a file from another user, use the following command: `/request <username> <filename>`. E.g: `/request sam#1234 Cargo.toml`.

**Send File:** Once another user has requested a file from you, you can send that file using: `/send`. If you do not want to send the file, you can deny the request with `/deny`.

## Network Properties
The current application will only work over a local network, however a bootstrapping network can easily be added. To do so, simply fill out the BOOTSTRAP_ADDR and BOOTSTRAP_PEER_ID const's  in `network.rs` with the details of your bootstrapping node. Once this has been done peer discovery and interaction should be possible through the application's usage of peer detail sharing with a Kademlia DHT.

### Author
Sam Willems 2025

