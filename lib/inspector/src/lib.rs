use composer::Topology;
use core::time::Duration;
use ratatui::{
    Frame, Terminal, backend::{
        Backend,
        CrosstermBackend,
    }, crossterm::{self, event::{
        Event,
        KeyCode,
        KeyEventKind,
        KeyModifiers,
        MouseEventKind,
    }}, layout::{
        Constraint,
        Layout,
        Position,
        Rect,
    }, style::{
        Color,
        Modifier,
        Style,
        Stylize,
    }, text::{
        Line,
        ToLine,
    }, widgets::{
        Block, Borders, Paragraph, Scrollbar, ScrollbarOrientation, Clear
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

use tui_input::{
    Input, backend::crossterm::EventHandler,
};

#[must_use]
struct App<'a> {
    namespace: String,
    topology: Topology,
    state: TreeState<&'a str>,
    items: Vec<TreeItem<'a, &'a str>>,
    file_scroll: u16,
    input: Input,
    search_string: String,
    next: bool,
    match_idx: isize,
    last_selected: Vec<&'a str>,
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
            input: Input::default(),
            search_string: String::from(""),
            next: false,
            match_idx: 0,
            last_selected: Vec::new(),
        }
    }

    fn clear_search(&mut self) {
        self.input.reset();
        self.search_string.clear();
        self.next = false;
        self.match_idx = 0;
    }

    fn draw(&mut self, frame: &mut Frame, focus: &Focus) {
        let border_color = match focus {
            Focus::FileFinder => Color::White,
            _ => Color::DarkGray,
        };

        let [main_area, footer] = frame.area().layout(&Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(1),
        ]));

        let main_block = Block::default()
                .title(Line::from(" tc inspect ").centered())
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray));

        // frame around the main area
        frame.render_widget(&main_block, main_area);

        // need to put the file scan in main block still and add search feature
        let [finder_area, file_area] = main_block.inner(main_area).layout(&Layout::horizontal([
            Constraint::Length(40),
            Constraint::Fill(1),
        ]));

        let sidebar = Tree::new(&self.items)
            .expect("all item identifiers are unique")
            .block(Block::bordered()
            .title(format!(" {} ", self.namespace.clone()))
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

        if selected != self.last_selected.as_slice() {
            self.file_scroll = 0;
            self.match_idx = 0;
            self.next = true;
            self.last_selected = selected.to_vec();
        }

        let detail = Detail {
            topology: self.topology.clone(),
            entity: entity.clone(),
            name: name,
            component: component,
        };

        frame.render_stateful_widget(sidebar, finder_area, &mut self.state);
        detail.render(frame, file_area, focus, &mut self.file_scroll, &self.search_string, &mut self.next, &self.match_idx);

        if matches!(focus, Focus::Search) {
            let width = 50u16.min(file_area.width / 2);
            let scroll = self.input.visual_scroll(width.saturating_sub(3) as usize);

            let pop_up = Rect::new(
                file_area.x + (file_area.width / 2).saturating_sub(width / 2), // centering
                file_area.y,
                width,
                3,
            );
            frame.render_widget(Clear, pop_up);

            frame.render_widget(
                Paragraph::new(self.input.to_line().white())
                    .scroll((0, scroll as u16))
                    .block(
                    Block::default()
                        .title(" search ")
                        .borders(Borders::ALL)
                        .style(Style::new().bg(Color::Black))
                        .border_style(Style::new().fg(Color::LightYellow)),
                ),
                pop_up);

            frame.set_cursor_position((pop_up.x + 1 + (self.input.visual_cursor().saturating_sub(scroll)) as u16, pop_up.y + 1));
        }

        let footer_text = match focus {
            Focus::FileFinder => Line::from(vec![
                " q-uit ".white().on_black(),
                " ←/→ ".white().on_black(),
                " ↑/↓ ".white().on_black(),
                " tab ".white().on_black(),
                " scroll ".white().on_black(),
                ]).centered(),
            Focus::File => Line::from(vec![
                " q-uit ".white().on_black(),
                " s-earch ".white().on_black(),
                " n/N ".white().on_black(),
                " c-lear ".white().on_black(),
                " tab ".white().on_black(),
                " ↑/↓ ".white().on_black(),
                " scroll ".white().on_black(),
                ]).centered(),
            Focus::Search => Line::from(vec![
                " enter ".white().on_black(),
                " esc ".white().on_black(),
            ]).centered(),
        };

        frame.render_widget(footer_text, footer);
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
            let evt = crossterm::event::read()?;
            let update = match evt {
                Event::Key(key) if key.kind != KeyEventKind::Press => false,
                Event::Key(key) => match (key.code, &focus) {
                    (KeyCode::Char('c'), _) if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                    (KeyCode::Enter, Focus::Search) => {
                                app.search_string = app.input.value().to_string();
                                focus = Focus::File;
                                app.next = true;
                                app.match_idx = 0;
                                true
                    },
                    (KeyCode::Esc, Focus::Search) => {
                                app.input.reset();
                                focus = Focus::File;
                                true
                    },
                    (_, Focus::Search) => {
                        app.input.handle_event(&Event::Key(key));
                        true
                    },
                    (KeyCode::Char('q'), _) => return Ok(()),
                    (KeyCode::Char('\n' | ' ') | KeyCode::Enter, Focus::FileFinder) => app.state.toggle_selected(),
                    (KeyCode::Left, Focus::FileFinder) => app.state.key_left(),
                    (KeyCode::Right, Focus::FileFinder) => app.state.key_right(),
                    (KeyCode::Down, Focus::FileFinder) => app.state.key_down(),
                    (KeyCode::Up, Focus::FileFinder) => app.state.key_up(),
                    (KeyCode::Esc, Focus::FileFinder) => app.state.select(Vec::new()),
                    (KeyCode::Home, Focus::FileFinder) => app.state.select_first(),
                    (KeyCode::End, Focus::FileFinder) => app.state.select_last(),
                    (KeyCode::PageDown, Focus::FileFinder) => app.state.scroll_down(3),
                    (KeyCode::PageUp, Focus::FileFinder) => app.state.scroll_up(3),
                    (KeyCode::Tab, Focus::FileFinder) => {
                        focus = Focus::File;
                        app.clear_search();
                        true
                    }
                    (KeyCode::Tab, Focus::File) => {
                        focus = Focus::FileFinder;
                        app.clear_search();
                        true
                    }
                    (KeyCode::Char('s'), Focus::File) =>{ focus = Focus::Search; true }
                    (KeyCode::Char('c'), Focus::File) => {
                        app.clear_search();
                        true
                    }
                    (KeyCode::Char('n'), Focus::File) => { app.match_idx += 1; app.next = true; true }
                    (KeyCode::Char('N'), Focus::File) => { app.match_idx -= 1; app.next = true; true }
                    (KeyCode::Down, Focus::File) => {
                        app.file_scroll = app.file_scroll.saturating_add(1);
                        true
                    }
                    (KeyCode::Up, Focus::File) => {
                        let initial = app.file_scroll;
                        app.file_scroll = initial.saturating_sub(1);
                        initial != app.file_scroll
                    }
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
                    (MouseEventKind::Down(_button), Focus::FileFinder | Focus::File) => {
                        app.state.click_at(Position::new(mouse.column, mouse.row))
                    }
                    _ => false,
                }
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
