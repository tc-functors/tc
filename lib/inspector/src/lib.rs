use composer::Topology;
use core::time::Duration;
use ratatui::{
    Frame,
    Terminal,
    backend::{
        Backend,
        CrosstermBackend,
    },
    crossterm,
    crossterm::event::{
        Event,
        KeyCode,
        KeyEventKind,
        KeyModifiers,
        MouseEventKind,
    },
    layout::{
        Constraint,
        Direction,
        Layout,
        Position,
    },
    style::{
        Color,
        Modifier,
        Style,
    },
    widgets::{
        Block,
        Borders,
        Scrollbar,
        ScrollbarOrientation,
    },
};
use std::time::Instant;
use tui_tree_widget::{
    Tree,
    TreeItem,
    TreeState,
};

mod color;
mod detail;
mod tree;

use detail::{
    Detail,
    Focus
};

#[must_use]
struct App<'a> {
    namespace: String,
    topology: Topology,
    state: TreeState<&'a str>,
    items: Vec<TreeItem<'a, &'a str>>,
    file_scroll: u16
}

impl<'a> App<'a> {
    fn new(topology: &'a Topology) -> Self {
        Self {
            namespace: topology.namespace.clone(),
            topology: topology.clone(),
            state: TreeState::default(),
            items: vec![
                tree::make_events(topology),
                tree::make_routes(topology),
                tree::make_functions(topology),
                tree::make_mutations(topology),
                tree::make_pages(topology),
                tree::make_channels(topology),
                tree::make_queues(topology),
                tree::make_roles(topology),
            ],
            file_scroll: 0,
        }
    }

    fn draw(&mut self, frame: &mut Frame, focus: &Focus) {
        let border_color = match focus {
            Focus::FileFinder => Color::White,
            _ => Color::DarkGray,
        };

        let area = frame.area();

        let layout = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(40), Constraint::Percentage(60)])
            .split(area);

        let sidebar = Tree::new(&self.items)
            .expect("all item identifiers are unique")
            .block(Block::bordered()
            .title(self.namespace.clone())
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
        )
            .experimental_scrollbar(Some(
                Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .begin_symbol(None)
                    .track_symbol(None)
                    .end_symbol(None),
            ))
            .highlight_style(
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::LightGreen)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("");

        let selected = self.state.selected();
        let entity = selected.into_iter().nth(0).unwrap_or(&"").to_string();
        let name = selected.into_iter().nth(1).unwrap_or(&"").to_string();
        let component = selected.into_iter().nth(2).unwrap_or(&"").to_string();

        let detail = Detail {
            topology: self.topology.clone(),
            entity: entity.clone(),
            name: name,
            component: component,
        };

        frame.render_stateful_widget(sidebar, layout[0], &mut self.state);
        detail.render(frame, layout[1], focus, self.namespace.clone(), &mut self.file_scroll);
    }
}

fn run_app<B>(terminal: &mut Terminal<B>, mut app: App) -> Result<(), B::Error>
where
    B: Backend,
    B::Error: From<std::io::Error>,
{
    const DEBOUNCE: Duration = Duration::from_millis(20); // 50 FPS
    let mut focus = Focus::FileFinder;
    terminal.draw(|frame| app.draw(frame, &focus))?;

    let mut debounce: Option<Instant> = None;
    // highlights which section is relevant for the key strokes


    loop {
        let timeout = debounce.map_or(DEBOUNCE, |start| DEBOUNCE.saturating_sub(start.elapsed()));
        if crossterm::event::poll(timeout)? {
            let update = match crossterm::event::read()? {
                Event::Key(key) if !matches!(key.kind, KeyEventKind::Press) => false,
                Event::Key(key) => match (key.code, &focus) {
                    (KeyCode::Char('c'), _) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Ok(());
                    }
                    (KeyCode::Char('q'), _) => return Ok(()),
                    (KeyCode::Char('\n' | ' '), Focus::FileFinder) => app.state.toggle_selected(),
                    (KeyCode::Left, Focus::FileFinder) => app.state.key_left(),
                    (KeyCode::Right, Focus::FileFinder) => app.state.key_right(),
                    (KeyCode::Down, Focus::FileFinder) => app.state.key_down(),
                    (KeyCode::Up, Focus::FileFinder) => app.state.key_up(),
                    (KeyCode::Esc, Focus::FileFinder) => app.state.select(Vec::new()),
                    (KeyCode::Home, Focus::FileFinder) => app.state.select_first(),
                    (KeyCode::End, Focus::FileFinder) => app.state.select_last(),
                    (KeyCode::PageDown, Focus::FileFinder) => app.state.scroll_down(3),
                    (KeyCode::PageUp, Focus::FileFinder) => app.state.scroll_up(3),
                    (KeyCode::Tab, _) => {
                        focus = match focus {
                            Focus::FileFinder => Focus::File,
                            Focus::File => Focus::FileFinder,
                        };
                        true
                    },
                    _ => false,
                },
                Event::Mouse(mouse) => match (mouse.kind, &focus) {
                    (MouseEventKind::ScrollDown, Focus::FileFinder) => app.state.scroll_down(1),
                    (MouseEventKind::ScrollUp, Focus::FileFinder) => app.state.scroll_up(1),
                    (MouseEventKind::ScrollDown, Focus::File) => {
                        app.file_scroll = app.file_scroll.saturating_add(1);
                        true
                    },
                    (MouseEventKind::ScrollUp, Focus::File) => {
                        let initial = app.file_scroll;
                        app.file_scroll = initial.saturating_sub(1);
                        initial != app.file_scroll
                    },
                    (MouseEventKind::Down(_button), Focus::FileFinder) => {
                        app.state.click_at(Position::new(mouse.column, mouse.row))
                    }
                    _ => false,
                },
                Event::Resize(_, _) => true,
                _ => false,
            };
            if update {
                debounce.get_or_insert_with(Instant::now);
            }
        }
        if debounce.is_some_and(|debounce| debounce.elapsed() > DEBOUNCE) {
            terminal.draw(|frame| {
                app.draw(frame, &focus);

                // Performance info in top right corner
                {

                    // frame.render_widget(
                    //     Span::styled(text, Style::new().fg(Color::Black).bg(Color::Gray)),
                    //     area,
                    // );
                }
            })?;

            debounce = None;
        }
    }
}

pub fn run(topology: &Topology) -> std::io::Result<()> {
    // Terminal initialization
    crossterm::terminal::enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    crossterm::execute!(
        stdout,
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    // App
    let app = App::new(topology);
    let res = run_app(&mut terminal, app);

    // restore terminal
    crossterm::terminal::disable_raw_mode()?;
    crossterm::execute!(
        terminal.backend_mut(),
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::event::DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    if let Err(err) = res {
        println!("{err:?}");
    }

    Ok(())
}
