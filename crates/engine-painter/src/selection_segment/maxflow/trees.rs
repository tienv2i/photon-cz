use std::collections::VecDeque;

use super::{CANCEL_EVERY, EPS, Graph, NONE, TERMINAL};

impl Graph {
    pub(crate) fn maxflow_bk_with(&mut self, cancel: &dyn Fn() -> bool) -> Option<f64> {
        if cancel() {
            return None;
        }
        let n = self.node_count();
        let mut queue: VecDeque<u32> = VecDeque::new();
        let mut orphans: VecDeque<u32> = VecDeque::new();
        for i in 0..n {
            self.active[i] = false;
            self.ts[i] = 0;
            if self.tr_cap[i].abs() > EPS {
                self.is_sink[i] = self.tr_cap[i] < 0.0;
                self.parent[i] = TERMINAL;
                self.dist[i] = 1;
                self.active[i] = true;
                queue.push_back(i as u32);
            } else {
                self.parent[i] = NONE;
            }
        }
        let mut time = 0u32;
        let mut steps = 0u32;
        while let Some(i) = queue.pop_front() {
            steps = steps.wrapping_add(1);
            if steps.is_multiple_of(CANCEL_EVERY) && cancel() {
                return None;
            }
            let i = i as usize;
            self.active[i] = false;
            if self.parent[i] == NONE {
                continue;
            }
            // Growth stage.
            let mut contact = NONE;
            let sink = self.is_sink[i];
            let mut a = self.first[i];
            while a != NONE {
                let au = a as usize;
                let j = self.head[au] as usize;
                let cap = if sink { self.r_cap[au ^ 1] } else { self.r_cap[au] };
                if cap > EPS {
                    if self.parent[j] == NONE {
                        self.is_sink[j] = sink;
                        self.parent[j] = a ^ 1;
                        self.ts[j] = self.ts[i];
                        self.dist[j] = self.dist[i] + 1;
                        if !self.active[j] {
                            self.active[j] = true;
                            queue.push_back(j as u32);
                        }
                    } else if self.is_sink[j] != sink {
                        // Arc from the S side to the T side.
                        contact = if sink { a ^ 1 } else { a };
                        break;
                    } else if self.ts[j] <= self.ts[i] && self.dist[j] > self.dist[i] {
                        // Heuristic: shorten paths to the terminal.
                        self.parent[j] = a ^ 1;
                        self.ts[j] = self.ts[i];
                        self.dist[j] = self.dist[i] + 1;
                    }
                }
                a = self.next[au];
            }
            if contact == NONE {
                continue;
            }
            // Keep scanning this node after the augmentation.
            if !self.active[i] {
                self.active[i] = true;
                queue.push_front(i as u32);
            }
            time += 1;
            self.augment(contact as usize, &mut orphans);
            // Adoption stage.
            while let Some(o) = orphans.pop_front() {
                self.adopt(o as usize, time, &mut queue, &mut orphans);
            }
        }
        if cancel() { None } else { Some(self.flow) }
    }
}
