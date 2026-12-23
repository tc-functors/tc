use crate::color::ansi_to_spans;
use colored_json::to_colored_json_auto;
use composer::{
    Topology,
    aws::mutation::Resolver,
};
use ratatui::{
    Frame, layout::Rect, style::{Color, Style}, text::Span,
};
use ratatui::text::{
    Line
};
use ratatui::widgets::{
    Paragraph, Block, Borders,
};
use serde_derive::{
    Deserialize,
    Serialize,
};
use std::collections::HashMap;

pub fn render_paragraph(json: String, frame: &mut Frame, area: Rect, focus: &Focus, name: &str, scroll: &mut u16, search_string: &str, next: &mut bool, idx: &isize) {
    let border_color = match focus {
        Focus::File => Color::White,
        _ => Color::DarkGray,
    };

    let lines: Vec<Line> = json.lines()
                            .map(|j| Line::from(ansi_to_spans(j)))
                            .collect();

    let plain: Vec<String> = lines.iter().map(|l| l.to_string()).collect();

    let query = search_string.to_lowercase();
    let matching: Vec<usize> = if query.is_empty() {
        vec![]
     } else {
        plain.iter()
            .enumerate()
            .filter(|(_, l)| l.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect()
     };

    let point: Option<usize> = if matching.is_empty() {
        None
    } else {
        // better than %, allows wrap around
        Some(idx.rem_euclid(matching.len() as isize) as usize)
    };
    let current: Option<usize> = point.map(|p| matching[p]);

    let height = area.height.saturating_sub(2) as usize;
    if *next {
        if let Some(line) = current {
            *scroll = line as u16;
        }
        *next = false;
    }
    *scroll = (*scroll).min(lines.len().saturating_sub(height) as u16);

    let title = match point {
        Some(p) => format!(" {name} match: {}/{} ", p + 1, matching.len()),
        None => format!(" {name} "),
    };

    // shadowing for search highlights
    let lines: Vec<Line> = lines.into_iter().enumerate().map(|(i, mut l)| {
        if query.is_empty() { return l; }
        let marker = if Some(i) == current {
            Span::styled("> ", Style::new().fg(Color::Yellow).bold())
        } else if matching.contains(&i) {
            Span::styled("* ", Style::new().fg(Color::Yellow).bold())
        } else {
            Span::raw("  ")
        };
        l.spans.insert(0, marker);
        l
    }).collect();

    // 0 for x scrolling
    let paragraph = Paragraph::new(lines).scroll((*scroll, 0)).block(
        Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color)),
    );

    frame.render_widget(paragraph, area);
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Types {
    input: HashMap<String, String>,
    output: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Mutation {
    resolver: Resolver,
    types: Types,
}

pub struct Detail {
    pub topology: Topology,
    pub entity: String,
    pub name: String,
    pub component: String,
}

impl Detail {
    pub fn render(&self, frame: &mut Frame, area: Rect, focus: &Focus, file_scroll: &mut u16, search_string: &str, next: &mut bool, idx: &isize) {
        if !self.name.is_empty() {
            match self.entity.as_ref() {
                "routes" => {
                    let d = self.topology.routes.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }
                "events" => {
                    let d = self.topology.events.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }

                "pages" => {
                    let d = self.topology.pages.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }

                "roles" => {
                    let d = self.topology.roles.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }

                "queues" => {
                    let d = self.topology.queues.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }

                "channels" => {
                    let d = self.topology.channels.get(&self.name).unwrap();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }

                "mutations" => {
                    if let Some(m) = self.topology.mutations.get("default") {
                        let d = m.resolvers.get(&self.name);
                        let mutation = Mutation {
                            resolver: d.unwrap().clone(),
                            types: Types {
                                input: m
                                    .types_map
                                    .get(&d.unwrap().input)
                                    .unwrap_or(&HashMap::new())
                                    .clone(),
                                output: m
                                    .types_map
                                    .get(&d.unwrap().output)
                                    .unwrap_or(&HashMap::new())
                                    .clone(),
                            },
                        };

                        let pretty = to_colored_json_auto(&mutation).unwrap();

                        render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                    }
                }

                "functions" => {
                    let f = self.topology.functions.get(&self.name).unwrap();
                    if !self.component.is_empty() {
                        let pretty = match self.component.as_ref() {
                            "build" => to_colored_json_auto(&f.build).unwrap(),
                            "runtime" => to_colored_json_auto(&f.runtime).unwrap(),
                            "environment" => to_colored_json_auto(&f.runtime.environment).unwrap(),
                            "role" => to_colored_json_auto(&f.runtime.role).unwrap(),
                            _ => to_colored_json_auto(&f).unwrap(),
                        };

                        render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                    }
                }

                _ => {
                    let d: HashMap<String, String> = HashMap::new();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }
            }
        } else {
            match self.entity.as_ref() {
                "mutations" => {
                    let d: HashMap<String, String> = HashMap::new();
                    let pretty = to_colored_json_auto(&d).unwrap();

                    render_paragraph(pretty, frame, area, focus, &self.name, file_scroll, search_string, next, idx);
                }
                _ => (),
            }
        }
    }
}

pub enum Focus {
    FileFinder,
    File,
    Search,
}
