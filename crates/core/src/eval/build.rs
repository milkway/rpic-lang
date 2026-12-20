//! `State` methods that build placed primitives — closed shapes,
//! lines/splines, arcs, text, blocks and braces. Split out of the eval
//! core to keep the module readable (#323).

use super::*;

impl State {
    /// `continue`: append another segment to the most recent line/spline,
    /// extending it from its current end in the current (or given) direction.
    pub(super) fn continue_obj(&mut self, obj: &Object) -> ER<usize> {
        let idx = self
            .shapes
            .iter()
            .rposition(|s| matches!(s, Shape::Path { .. } | Shape::Spline { .. }))
            .ok_or_else(|| EvalError {
                msg: "`continue` has no previous line to extend".into(),
                info: None,
            })?;
        let pidx = self.placed.iter().position(|pl| pl.shape == Some(idx));
        if let Some(pi) = pidx
            && self.placed[pi].closed_path
        {
            return err("polygon is closed");
        }
        let start = match &self.shapes[idx] {
            Shape::Path { pts, .. } | Shape::Spline { pts, .. } => *pts.last().unwrap(),
            _ => unreachable!(),
        };
        let deflen_h = self.env_dim(EnvVar::Linewid)?;
        let deflen_v = self.env_dim(EnvVar::Lineht)?;

        let mut pts = vec![start];
        let mut pend = Point::ZERO;
        let mut any = false;
        let mut moved = false;
        let mut last_dir = self.dir;
        for (ai, a) in obj.attrs.iter().enumerate() {
            match a {
                Attr::Direction(d, opt) => {
                    let dist = match opt {
                        Some(e) => self.expr_dim(e)?,
                        None => {
                            if horizontal(*d) {
                                deflen_h
                            } else {
                                deflen_v
                            }
                        }
                    };
                    moved = true;
                    pend = pend + dir_unit(*d) * dist;
                    last_dir = *d;
                    any = true;
                }
                Attr::Then => {
                    // after a `to` nothing is pending: `continue to A then
                    // to B` adds A and B, not A twice (dpic)
                    if moved {
                        let np = *pts.last().unwrap() + pend;
                        pts.push(np);
                    }
                    pend = Point::ZERO;
                    moved = false;
                }
                Attr::To(pos) => {
                    if pend != Point::ZERO {
                        let np = *pts.last().unwrap() + pend;
                        pts.push(np);
                        pend = Point::ZERO;
                    }
                    pts.push(self.eval_pos(pos)?);
                    any = true;
                    moved = false;
                }
                Attr::By(pos) => {
                    let dp = self.eval_pos(pos)?;
                    moved = true;
                    pend = pend + (dp - Point::ZERO);
                    any = true;
                }
                Attr::Dist(e, _) => {
                    let dist = self.expr_dim(e)?;
                    if bare_dist_counts(&obj.attrs, ai) {
                        moved = true;
                        pend = pend + dir_unit(last_dir) * dist;
                        any = true;
                    }
                }
                _ => {}
            }
        }
        if pend != Point::ZERO {
            let np = *pts.last().unwrap() + pend;
            pts.push(np);
        }
        if pts.len() == 1 && !any {
            let dist = if horizontal(self.dir) {
                deflen_h
            } else {
                deflen_v
            };
            pts.push(start + dir_unit(self.dir) * dist);
            last_dir = self.dir;
        }

        let new: Vec<Point> = pts[1..].to_vec();
        let (visible, head) = match &mut self.shapes[idx] {
            Shape::Path {
                pts: p,
                style,
                arrows,
                ..
            }
            | Shape::Spline {
                pts: p,
                style,
                arrows,
                ..
            } => {
                p.extend_from_slice(&new);
                (
                    (!style.invis, stroke_half_width(style)),
                    (!matches!(arrows, Arrowheads::None))
                        .then_some((style.arrow_ht, style.arrow_wid)),
                )
            }
            _ => unreachable!(),
        };
        // the segments added take the same room for a head as the first ones
        if let Some((ht, wid)) = head {
            self.arrowhead_room(&pts, ht, wid);
        }
        let end = *pts.last().unwrap();
        let mut bb = Bbox::new();
        for q in &new {
            self.layout_bbox.add(*q);
            bb.add(*q);
        }
        // seen or not, the path is on the page (no stroke to pad when not)
        self.bbox
            .union(&painted_bbox(&bb, if visible.0 { visible.1 } else { 0.0 }));
        self.pos = end;
        self.dir = last_dir;

        if let Some(pi) = pidx {
            self.placed[pi].end = end;
            self.placed[pi].bbox.add(end);
            self.placed[pi].center = (self.placed[pi].start + end) * 0.5;
            self.placed[pi].points.extend_from_slice(&new);
        }
        Ok(pidx.unwrap_or(idx))
    }

    /// dpic: room for an arrowhead at the end of every segment of `pts` —
    /// the two back corners of a head there — in the layout bounds.
    fn arrowhead_room(&mut self, pts: &[Point], ht: f64, wid: f64) {
        for seg in pts.windows(2) {
            let d = seg[1] - seg[0];
            let len = d.len();
            if len > f64::EPSILON {
                let u = d / len;
                let side = Point::new(-u.y, u.x) * (wid / 2.0);
                let back = seg[1] - u * ht;
                self.layout_bbox.add(back + side);
                self.layout_bbox.add(back - side);
            }
        }
    }

    /// rpic extension: a junction dot — circle machinery with `dotrad` as
    /// the default radius and a solid (gray-0) fill unless overridden, the
    /// exact geometry the classic `dot(P)` circuit macro produced.
    pub(super) fn closed_dot(&mut self, obj: &Object) -> ER<usize> {
        self.closed_impl(Prim::Circle, obj, true)
    }

    pub(super) fn closed(&mut self, p: Prim, obj: &Object) -> ER<usize> {
        self.closed_impl(p, obj, false)
    }

    fn closed_impl(&mut self, p: Prim, obj: &Object, dot: bool) -> ER<usize> {
        let mut style = self.style_of(obj)?;
        if dot && style.fill.is_none() {
            style.fill = Some(Fill::Gray(0.0));
        }
        let (text, fit_text) = self.text_and_fit_text_of(obj)?;
        let dir = self.dir_of(obj);
        let scale = self.scale_of(obj)?;

        // dimensions — `same` reuses the previous like-object's size as the
        // default; explicit ht/wid/rad still override.
        let prev = if obj.attrs.iter().any(|a| matches!(a, Attr::Same)) {
            self.last_dims_of(p)
        } else {
            None
        };
        let (mut w, mut h, mut rad);
        match p {
            Prim::Circle => {
                let def_r = prev.map(|(pw, _)| pw / 2.0).unwrap_or(self.env_dim(if dot {
                    EnvVar::Dotrad
                } else {
                    EnvVar::Circlerad
                })?);
                let r = self.dim(obj, DimKind::Rad)?.unwrap_or(def_r);
                let r = self.dim(obj, DimKind::Diam)?.map(|d| d / 2.0).unwrap_or(r);
                w = 2.0 * r;
                h = 2.0 * r;
                rad = r;
            }
            Prim::Ellipse => {
                let (dw, dh) = prev.unwrap_or((
                    self.env_dim(EnvVar::Ellipsewid)?,
                    self.env_dim(EnvVar::Ellipseht)?,
                ));
                w = self.dim(obj, DimKind::Wid)?.unwrap_or(dw);
                h = self.dim(obj, DimKind::Ht)?.unwrap_or(dh);
                rad = 0.0;
            }
            _ => {
                let (dw, dh) =
                    prev.unwrap_or((self.env_dim(EnvVar::Boxwid)?, self.env_dim(EnvVar::Boxht)?));
                w = self.dim(obj, DimKind::Wid)?.unwrap_or(dw);
                h = self.dim(obj, DimKind::Ht)?.unwrap_or(dh);
                // `same` keeps the previous box's corner radius too
                let def_rad = match prev {
                    Some(_) => self
                        .placed
                        .iter()
                        .rev()
                        .find(|pl| pl.kind == PKind::Box)
                        .map_or(0.0, |pl| pl.box_rad),
                    None => self.env_dim(EnvVar::Boxrad)?,
                };
                rad = self.dim(obj, DimKind::Rad)?.unwrap_or(def_rad);
            }
        }
        if let Some(fit_text) = fit_text {
            let (fit_w, fit_h) = fitted_text_size(&fit_text).ok_or_else(|| EvalError {
                msg: "`fit` requires visible text before the attribute".into(),
                info: None,
            })?;
            match p {
                Prim::Circle => {
                    if !self.has_dim(obj, DimKind::Rad) && !self.has_dim(obj, DimKind::Diam) {
                        let diam = fit_w.hypot(fit_h);
                        w = diam;
                        h = diam;
                        rad = diam / 2.0;
                    }
                }
                Prim::Ellipse => {
                    if !self.has_dim(obj, DimKind::Wid) {
                        w = fit_w;
                    }
                    if !self.has_dim(obj, DimKind::Ht) {
                        h = fit_h;
                    }
                }
                _ => {
                    if !self.has_dim(obj, DimKind::Wid) {
                        w = fit_w;
                    }
                    if !self.has_dim(obj, DimKind::Ht) {
                        h = fit_h;
                    }
                }
            }
        }
        w *= scale;
        h *= scale;
        rad *= scale;

        let extent = if horizontal(dir) { w } else { h };
        let center = self.place_closed_center(p, obj, dir, extent, (w, h), rad)?;

        let mut bb = Bbox::new();
        bb.add(center - Point::new(w / 2.0, h / 2.0));
        bb.add(center + Point::new(w / 2.0, h / 2.0));
        let layout_bb = if matches!(p, Prim::Box) {
            dpic_box_layout_bbox(center, w, h)
        } else {
            bb
        };
        self.layout_bbox.union(&layout_bb);
        if closed_shape_is_visible(&style) || style.invis {
            self.bbox
                .union(&painted_bbox(&bb, stroke_half_width(&style)));
        }
        self.union_text(center, &text);

        let shape = match p {
            Prim::Circle => Shape::Circle {
                c: center,
                r: rad,
                dot,
                style,
                text,
            },
            Prim::Ellipse => Shape::Ellipse {
                c: center,
                w,
                h,
                style,
                text,
            },
            _ => Shape::Box {
                c: center,
                w,
                h,
                rad,
                style,
                text,
            },
        };
        let layer = self.layer_of(obj, 0)?;
        self.push_shape(shape, layer)?;

        let half = dir_unit(dir) * (extent / 2.0);
        let start = center - half;
        let end = center + half;
        self.pos = end;
        self.dir = dir;
        let kind = match p {
            Prim::Circle => PKind::Circle,
            Prim::Ellipse => PKind::Ellipse,
            _ => PKind::Box,
        };
        let sh = self.shapes.len() - 1;
        let idx = self.record(kind, center, bb, start, end, 0.0, Some(sh));
        if matches!(kind, PKind::Box) {
            self.placed[idx].box_rad = rad;
        }
        Ok(idx)
    }

    pub(super) fn brace(&mut self, obj: &Object) -> ER<usize> {
        let style = self.style_of(obj)?;
        let text = self.text_of(obj)?;
        let start = self.find_from(obj)?.unwrap_or(self.pos);
        let has_to = obj.attrs.iter().any(|a| matches!(a, Attr::To(_)));
        let (end, last_dir) = self.brace_end(obj, start, has_to)?;
        let v = end - start;
        let len = v.len();
        if len <= 1e-12 {
            return err("brace endpoints must be distinct");
        }

        let depth = self
            .dim(obj, DimKind::Wid)?
            .unwrap_or(DEFAULT_BRACE_DEPTH)
            .abs();
        let pos = self.brace_pos_of(obj)?;
        let label_offset = self.brace_label_offset_of(obj)?;
        let side = brace_side(v / len, self.brace_side_dir(obj, has_to));
        let cubics = brace_cubics(start, end, side * depth, pos);
        let cusp = brace_cusp(&cubics).unwrap_or(start + v * pos);
        let label_at =
            cusp + side * (self.env_dim(EnvVar::Textoffset)? + TEXT_LINE_H + label_offset);
        let mut bb = cubics_bbox(&cubics);
        self.layout_bbox.union(&bb);
        if !style.invis {
            self.bbox
                .union(&painted_bbox(&bb, stroke_half_width(&style)));
        } else {
            self.bbox.union(&bb);
        }
        let text_bb = text_bbox(label_at, &text);
        self.bbox.union(&text_bb);
        bb.union(&text_bb);

        let shape = Shape::Brace {
            a: start,
            b: end,
            cubics: cubics.clone(),
            label_at,
            style,
            text,
        };
        let layer = self.layer_of(obj, 0)?;
        self.push_shape(shape, layer)?;

        self.pos = end;
        self.dir = last_dir;
        let sh = self.shapes.len() - 1;
        let idx = self.record(PKind::Brace, cusp, bb, start, end, 0.0, Some(sh));
        self.placed[idx].points = sample_cubics(&cubics, 6);
        Ok(idx)
    }

    fn brace_end(&mut self, obj: &Object, start: Point, has_to: bool) -> ER<(Point, Dir)> {
        if has_to {
            let mut end = None;
            for a in &obj.attrs {
                if let Attr::To(pos) = a {
                    end = Some(self.eval_pos(pos)?);
                }
            }
            let end = end.unwrap();
            return Ok((end, nearest_dir(end - start)));
        }

        let mut pend = Point::ZERO;
        let mut any = false;
        let mut last_dir = self.dir;
        for (ai, a) in obj.attrs.iter().enumerate() {
            match a {
                Attr::Direction(d, opt) => {
                    let dist = match opt {
                        Some(e) => self.expr_dim(e)?,
                        None => {
                            if horizontal(*d) {
                                self.env_dim(EnvVar::Linewid)?
                            } else {
                                self.env_dim(EnvVar::Lineht)?
                            }
                        }
                    };
                    pend = pend + dir_unit(*d) * dist;
                    last_dir = *d;
                    any = true;
                }
                Attr::By(pos) => {
                    pend = pend + self.eval_pos(pos)?;
                    any = true;
                }
                Attr::Dist(e, _) => {
                    let dist = self.expr_dim(e)?;
                    if bare_dist_counts(&obj.attrs, ai) {
                        pend = pend + dir_unit(last_dir) * dist;
                        any = true;
                    }
                }
                _ => {}
            }
        }
        if any {
            Ok((start + pend, last_dir))
        } else {
            let dist = if horizontal(self.dir) {
                self.env_dim(EnvVar::Linewid)?
            } else {
                self.env_dim(EnvVar::Lineht)?
            };
            Ok((start + dir_unit(self.dir) * dist, self.dir))
        }
    }

    fn brace_side_dir(&self, obj: &Object, has_to: bool) -> Option<Dir> {
        if !has_to {
            return None;
        }
        obj.attrs.iter().rev().find_map(|a| match a {
            Attr::Direction(d, None) => Some(*d),
            _ => None,
        })
    }

    fn brace_pos_of(&mut self, obj: &Object) -> ER<f64> {
        let mut pos = DEFAULT_BRACE_POS;
        for a in &obj.attrs {
            if let Attr::BracePos(e) = a {
                pos = self.eval_expr(e)?;
            }
        }
        if !pos.is_finite() || pos <= 0.0 || pos >= 1.0 {
            return err("bracepos must be between 0 and 1");
        }
        Ok(pos)
    }

    fn brace_label_offset_of(&mut self, obj: &Object) -> ER<f64> {
        let mut offset = 0.0;
        for a in &obj.attrs {
            if let Attr::BraceLabelOffset(e) = a {
                offset = self.expr_dim(e)?;
            }
        }
        Ok(offset)
    }

    pub(super) fn open(&mut self, p: Prim, obj: &Object) -> ER<usize> {
        let mut style = self.style_of(obj)?;
        // `wid`/`ht` on a line size its arrowheads, as in dpic; zero is
        // no size at all and leaves the default
        if let Some(wid) = self.dim(obj, DimKind::Wid)?.filter(|w| *w != 0.0) {
            style.arrow_wid = wid;
        }
        if let Some(ht) = self.dim(obj, DimKind::Ht)?.filter(|h| *h != 0.0) {
            style.arrow_ht = ht;
        }
        let mut text = self.text_of(obj)?;
        let line_wid = style.arrow_wid;
        let line_ht = style.arrow_ht;
        let is_move = matches!(p, Prim::Move);
        if is_move {
            style.invis = true;
            style.invis_bounds = true;
        }
        let (deflen_h, deflen_v) = if is_move {
            (
                self.env_dim(EnvVar::Movewid)?,
                self.env_dim(EnvVar::Moveht)?,
            )
        } else {
            (
                self.env_dim(EnvVar::Linewid)?,
                self.env_dim(EnvVar::Lineht)?,
            )
        };
        let same_vec = if obj.attrs.iter().any(|a| matches!(a, Attr::Same)) {
            self.last_open_vector(p)
        } else {
            None
        };

        // starting point
        let start = self.find_from(obj)?.unwrap_or(self.pos);
        let mut pts = vec![start];
        let mut pend = Point::ZERO;
        let mut any = false;
        let mut last_dir = self.dir;
        let mut closed = false;
        // the last vertex was given outright (`from`, `to`) and no segment
        // has been asked for since
        let mut after_to = true;
        // a segment was asked for since the last vertex, whatever its length
        let mut asked = false;
        let mut seen_then = false;
        // `same` came before anything else
        let mut same_first = false;
        // `with .corner at P` / `at P`: the last one of the last segment
        // counts, read where it stands (dpic)
        let mut placement: Option<(Corner, Point)> = None;
        // dpic: inside one segment, direction words and `to P` make ONE
        // end point — `right to P` ends at P (the move before the `to` is
        // dropped) and `to P right` ends half an inch right of P. `by`
        // keeps its own vertex.
        let mut pend_by = false;
        let mut to_idx: Option<usize> = None;

        for (ai, a) in obj.attrs.iter().enumerate() {
            if matches!(a, Attr::Direction(..) | Attr::By(_) | Attr::Dist(..)) {
                after_to = false;
                asked = true;
            }
            match a {
                Attr::At(at) => placement = Some((Corner::Center, self.eval_pos(at)?)),
                Attr::With {
                    anchor: WithAnchor::Corner(c),
                    at,
                } => placement = Some((*c, self.eval_pos(at)?)),
                Attr::With {
                    anchor: WithAnchor::Plain,
                    at,
                } => placement = Some((Corner::Center, self.eval_pos(at)?)),
                Attr::Same => match same_vec {
                    Some(v) if any => {
                        // after a `then`: the segment repeats the last line
                        pend = pend + v;
                        after_to = false;
                        asked = true;
                    }
                    _ => same_first = true,
                },
                Attr::Direction(d, opt) => {
                    if closed {
                        return err("polygon is closed");
                    }
                    let dist = match opt {
                        Some(e) => self.expr_dim(e)?,
                        None => {
                            if horizontal(*d) {
                                deflen_h
                            } else {
                                deflen_v
                            }
                        }
                    };
                    pend = pend + dir_unit(*d) * dist;
                    last_dir = *d;
                    any = true;
                }
                Attr::Then => {
                    if closed {
                        return err("polygon is closed");
                    }
                    // `to P then to Q`: nothing is pending after `to P`, and
                    // a repeated vertex would put a corner in a spline
                    // (#492). A segment that was asked for is kept even at
                    // zero length (`then up 0`), as dpic keeps it.
                    // a placement belongs to the segment it is written in
                    placement = None;
                    seen_then = true;
                    asked = false;
                    if !any {
                        // a leading `then` closes an empty first segment,
                        // which is the default move, as in dpic (#500), or
                        // the last line again after `same`
                        let first = match same_vec.filter(|_| same_first) {
                            Some(v) => v,
                            None => {
                                let dist = if horizontal(last_dir) {
                                    deflen_h
                                } else {
                                    deflen_v
                                };
                                dir_unit(last_dir) * dist
                            }
                        };
                        pts.push(start + first);
                        any = true;
                    } else if !after_to {
                        match to_idx {
                            Some(i) if !pend_by => pts[i] = pts[i] + pend,
                            _ => {
                                let np = *pts.last().unwrap() + pend;
                                pts.push(np);
                            }
                        }
                        pend = Point::ZERO;
                    }
                    // a second `then` in a row is an empty segment of its own
                    after_to = false;
                    to_idx = None;
                    pend_by = false;
                }
                Attr::To(pos) => {
                    if closed {
                        return err("polygon is closed");
                    }
                    if pend != Point::ZERO {
                        match to_idx {
                            // `to A right to B`: A's vertex took the move
                            Some(i) if !pend_by => pts[i] = pts[i] + pend,
                            _ if pend_by => {
                                let np = *pts.last().unwrap() + pend;
                                pts.push(np);
                            }
                            // `right to P`: the move is dropped
                            _ => {}
                        }
                        pend = Point::ZERO;
                    }
                    pend_by = false;
                    pts.push(self.eval_pos(pos)?);
                    to_idx = Some(pts.len() - 1);
                    any = true;
                    after_to = true;
                    asked = false;
                }
                Attr::By(pos) => {
                    if closed {
                        return err("polygon is closed");
                    }
                    let d = self.eval_pos(pos)?;
                    pend = pend + (d - Point::ZERO);
                    pend_by = true;
                    any = true;
                }
                Attr::Dist(e, _) => {
                    if closed {
                        return err("polygon is closed");
                    }
                    let dist = self.expr_dim(e)?;
                    if bare_dist_counts(&obj.attrs, ai) {
                        pend = pend + dir_unit(last_dir) * dist;
                        any = true;
                    }
                }
                Attr::Close => {
                    if pend != Point::ZERO {
                        // the pending move ends its segment by the same
                        // rule as everywhere else
                        match to_idx {
                            Some(i) if !pend_by => pts[i] = pts[i] + pend,
                            _ => {
                                let np = *pts.last().unwrap() + pend;
                                pts.push(np);
                            }
                        }
                        pend = Point::ZERO;
                    }
                    to_idx = None;
                    pend_by = false;
                    if pts.len() < 3 {
                        return err("need at least 3 vertices in order to close the polygon");
                    }
                    if closed {
                        return err("polygon already closed");
                    }
                    let first = pts[0];
                    let last = *pts.last().unwrap();
                    if first.dist(last) > 1e-12 {
                        let closing = first - last;
                        pts.push(first);
                        last_dir = nearest_dir(closing);
                    }
                    closed = true;
                    any = true;
                    asked = false;
                }
                _ => {}
            }
        }
        // the last segment of a path with `then` is kept even at zero
        // length (`to P then up 0`), as dpic keeps it
        if pend != Point::ZERO || (asked && seen_then) {
            match to_idx {
                Some(i) if !pend_by => pts[i] = pts[i] + pend,
                _ => {
                    let np = *pts.last().unwrap() + pend;
                    pts.push(np);
                }
            }
        }
        if pts.len() == 1 && !any {
            if let Some(v) = same_vec.filter(|v| v.len() > 1e-12) {
                pts.push(start + v);
                last_dir = nearest_dir(v);
            } else {
                // bare line/arrow/move in the current direction
                let dist = if horizontal(self.dir) {
                    deflen_h
                } else {
                    deflen_v
                };
                pts.push(start + dir_unit(self.dir) * dist);
                last_dir = self.dir;
            }
        }

        // `with .corner at P` / `at P` on a linear object: dpic translates the
        // whole path so that corner (`.c` for a bare `at`) lands on P (#497).
        if let Some((corner, target)) = placement {
            let delta = target - open_anchor(&pts, corner, closed);
            for pt in pts.iter_mut() {
                *pt = *pt + delta;
            }
        }

        // `chop`: positive values trim each end; negative values extend it,
        // as in dpic examples such as `chop 0 chop -0.1`.
        if let Some((start_chop, end_chop)) = self.chop_of(obj)?
            && pts.len() >= 2
        {
            let n = pts.len();
            if start_chop != 0.0 {
                let d0 = pts[1] - pts[0];
                let l0 = d0.len();
                if l0 > f64::EPSILON && (start_chop < 0.0 || l0 > start_chop) {
                    pts[0] = pts[0] + d0 / l0 * start_chop;
                }
            }
            if end_chop != 0.0 {
                let d1 = pts[n - 2] - pts[n - 1];
                let l1 = d1.len();
                if l1 > f64::EPSILON && (end_chop < 0.0 || l1 > end_chop) {
                    pts[n - 1] = pts[n - 1] + d1 / l1 * end_chop;
                }
            }
        }

        // arrowheads
        let arrows = self.arrows_of(obj, matches!(p, Prim::Arrow));

        let mut bb = Bbox::new();
        for pt in &pts {
            bb.add(*pt);
        }
        self.layout_bbox.union(&bb);
        // dpic: a line that carries an arrowhead takes room for one at the
        // end of EVERY segment — the two back corners of a head there —
        // whichever end the heads are drawn at, visible or not. It is what
        // makes `[arrow]` 0.05 high, and it sizes the blocks Circuit_macros
        // builds its contacts and relays from.
        if !matches!(arrows, Arrowheads::None) {
            self.arrowhead_room(&pts, style.arrow_ht, style.arrow_wid);
        }
        if !style.invis {
            self.bbox
                .union(&painted_bbox(&bb, stroke_half_width(&style)));
        } else {
            self.bbox.union(&bb);
        }

        let end = *pts.last().unwrap();
        let center = if closed {
            (bb.min + bb.max) * 0.5
        } else {
            (pts[0] + end) * 0.5
        };
        self.union_text(center, &text);
        let kind = match p {
            Prim::Spline => PKind::Spline,
            Prim::Move => PKind::Move,
            _ => PKind::Line,
        };
        let tension = if matches!(p, Prim::Spline) {
            let mut t = None;
            for a in &obj.attrs {
                if let Attr::SplineTension(e) = a {
                    t = Some(self.eval_expr(e)?);
                }
            }
            t
        } else {
            None
        };
        // rpic `aligned`: rotate any aligned label to the segment's angle
        // (start → end), normalized to keep text upright.
        if text.iter().any(|l| l.aligned) {
            let seg = end - pts[0];
            if seg.x.abs() > 1e-9 || seg.y.abs() > 1e-9 {
                let deg = readable_angle(seg.y.atan2(seg.x).to_degrees());
                // a ~horizontal segment leaves the label upright (no transform)
                if deg.abs() > 1e-6 {
                    for l in text.iter_mut().filter(|l| l.aligned && l.rotate.is_none()) {
                        l.rotate = Some(deg);
                    }
                }
            }
        }
        let shape = if matches!(p, Prim::Spline) {
            Shape::Spline {
                pts: pts.clone(),
                tension,
                arrows,
                style,
                text,
            }
        } else {
            Shape::Path {
                pts: pts.clone(),
                closed,
                arrows,
                style,
                text,
            }
        };
        let layer = self.layer_of(obj, 0)?;
        self.push_shape(shape, layer)?;

        self.pos = end;
        self.dir = last_dir;
        let sh = self.shapes.len() - 1;
        let idx = self.record(kind, center, bb, pts[0], end, 0.0, Some(sh));
        self.placed[idx].arrow = matches!(p, Prim::Arrow);
        self.placed[idx].points = pts;
        self.placed[idx].line_wid = line_wid;
        self.placed[idx].line_ht = line_ht;
        self.placed[idx].closed_path = closed;
        Ok(idx)
    }

    pub(super) fn arc(&mut self, obj: &Object) -> ER<usize> {
        let mut style = self.style_of(obj)?;
        if let Some(wid) = self.dim(obj, DimKind::Wid)?.filter(|w| *w != 0.0) {
            style.arrow_wid = wid;
        }
        if let Some(ht) = self.dim(obj, DimKind::Ht)?.filter(|h| *h != 0.0) {
            style.arrow_ht = ht;
        }
        let text = self.text_of(obj)?;
        let start = self.find_from(obj)?.unwrap_or(self.pos);
        // `arc same` draws the previous arc again from here (dpic): its
        // radius and sense, entered in the direction that one was entered
        // in — or, if that one was drawn `to` a point, to the point as far
        // from here. What this arc says itself still decides.
        let same_arc = if obj.attrs.iter().any(|a| matches!(a, Attr::Same)) {
            self.placed
                .iter()
                .rev()
                .find(|pl| pl.kind == PKind::Arc)
                .map(|pl| {
                    let cw = pl
                        .shape
                        .and_then(|s| self.shapes.get(s))
                        .is_some_and(|sh| matches!(sh, Shape::Arc { cw, .. } if *cw));
                    (pl.radius, cw, pl.arc_dirs, pl.end - pl.start)
                })
        } else {
            None
        };
        // With nothing of its own said about radius, sense, direction or
        // end, it is that arc itself, moved: (centre − start, r, a0, a1,
        // sense, the direction it left in).
        let same_copy = if obj.attrs.iter().any(|a| matches!(a, Attr::Same))
            && !obj.attrs.iter().any(|a| {
                matches!(
                    a,
                    Attr::Cw
                        | Attr::Ccw
                        | Attr::Direction(..)
                        | Attr::Dim(DimKind::Rad, _)
                        | Attr::To(..)
                        | Attr::At(..)
                        | Attr::With { .. }
                )
            }) {
            self.placed
                .iter()
                .rev()
                .find(|pl| pl.kind == PKind::Arc)
                .and_then(|pl| match self.shapes.get(pl.shape?)? {
                    Shape::Arc {
                        c, r, a0, a1, cw, ..
                    } => Some((*c - pl.start, *r, *a0, *a1, *cw, pl.arc_dirs.map(|d| d.1))),
                    _ => None,
                })
        } else {
            None
        };
        let cw = self.arc_cw_of(obj).unwrap_or(same_arc.is_some_and(|s| s.1));
        let arc_dir = self.dir_of(obj);
        let rad_attr = self.dim(obj, DimKind::Rad)?.or(same_arc.map(|s| s.0));
        let mut to = self.dest_of(obj)?;
        match same_arc {
            Some((_, _, Some((entry, _)), _)) => self.dir = entry,
            Some((_, _, None, chord)) if to.is_none() => to = Some(start + chord),
            _ => {}
        }
        let entry_dir = self.dir;
        let explicit_center = if to.is_some() {
            self.arc_explicit_center(obj)?
        } else {
            None
        };

        let free_words: Vec<Dir> = obj
            .attrs
            .iter()
            .filter_map(|a| match a {
                Attr::Direction(d, _) => Some(*d),
                _ => None,
            })
            .collect();
        let mut free_exit = None;
        let mut moved = Point::ZERO;
        // the sense the arc is drawn in: a direction word may reverse it
        let mut drawn_cw = cw;
        // (center, radius, start angle, end angle)
        let (center, r, a0, a1) = if let Some((to_center, r, a0, a1, was_cw, left)) = same_copy {
            drawn_cw = was_cw;
            free_exit = left;
            (start + to_center, r, a0, a1)
        } else if let Some(end) = to {
            // arc from `start` to `to`, optional radius
            let chord = end - start;
            let clen = chord.len();
            if clen < 1e-9 {
                return err("degenerate arc: `from` and `to` coincide");
            }
            let r = rad_attr
                .unwrap_or(self.env_dim(EnvVar::Arcrad)?)
                .max(clen / 2.0);
            let dx = chord.x;
            let dy = chord.y;
            let ts = dx * dx + dy * dy;
            let mut t = ((4.0 * r * r - ts).max(0.0) / ts).sqrt();
            let arc_sign = if cw { -1.0 } else { 1.0 };
            // Dpic uses the prevailing direction to choose between the two
            // possible circle centers for a chord/radius pair.
            match arc_dir {
                Dir::Up => {
                    if arc_sign * ((-dx) - (t * dy)) < 0.0 {
                        t = -t;
                    }
                }
                Dir::Down => {
                    if arc_sign * ((-dx) - (t * dy)) > 0.0 {
                        t = -t;
                    }
                }
                Dir::Right => {
                    if arc_sign * (dy - (t * dx)) < 0.0 {
                        t = -t;
                    }
                }
                Dir::Left => {
                    if arc_sign * (dy - (t * dx)) > 0.0 {
                        t = -t;
                    }
                }
            }
            let center = start + Point::new(0.5 * (dx + t * dy), 0.5 * (dy - t * dx));
            let (center, r) = if let Some(center) = explicit_center {
                (center, end.dist(center))
            } else {
                (center, r)
            };
            let (a0, a1) = arc_angles(center, start, end, cw);
            (center, r, a0, a1)
        } else {
            // default: a quarter turn from the current heading. dpic: a
            // length after a direction word is the radius (`arc down 1`),
            // and the last of it and `rad` decides.
            let worded = obj.attrs.iter().rev().find_map(|a| match a {
                Attr::Dim(DimKind::Rad, _) => Some(None),
                Attr::Direction(_, Some(e)) => Some(Some(e)),
                _ => None,
            });
            let r = match worded {
                Some(Some(e)) => self.expr_dim(e)?,
                _ => rad_attr.unwrap_or(self.env_dim(EnvVar::Arcrad)?),
            };
            let din = dir_unit(self.dir);
            let normal = if cw {
                Point::new(din.y, -din.x)
            } else {
                Point::new(-din.y, din.x)
            };
            let center = start + normal * r;
            let a0 = (start - center).y.atan2((start - center).x);
            // dpic: a direction word on a free arc does not move its centre
            // or its start. If it names the opposite of the way the arc
            // would leave, the arc turns the other way round the same
            // centre; and the direction left behind is the word, turned.
            // Several words apply one after the other.
            let mut turn_cw = cw;
            let mut leaves = quarter_turn(self.dir, cw);
            for word in &free_words {
                if *word == opposite(leaves) {
                    turn_cw = !turn_cw;
                }
                leaves = quarter_turn(*word, turn_cw);
                free_exit = Some(leaves);
            }
            drawn_cw = turn_cw;
            let sweep = if turn_cw { -PI / 2.0 } else { PI / 2.0 };
            let a1 = a0 + sweep;
            // dpic: `at P` / `with .x at P` move the whole arc so that the
            // named point (its centre by default; a compass point of its
            // circle, its start or its end) lands on P. Justified text
            // chooses the point for a plain `at`, as on a box.
            let on_circle = |c: Corner| {
                let d = corner_offset(c, 2.0 * r, 2.0 * r);
                if d.x != 0.0 && d.y != 0.0 {
                    d * std::f64::consts::FRAC_1_SQRT_2
                } else {
                    d
                }
            };
            let plan = placement(obj);
            let mut target = None;
            if let Some(pos) = plan.pos {
                let named = match plan.with {
                    None | Some(WithAnchor::Plain | WithAnchor::Corner(Corner::Center)) => {
                        Some(center)
                    }
                    Some(WithAnchor::Corner(Corner::Start)) => Some(start),
                    Some(WithAnchor::Corner(Corner::End)) => {
                        Some(center + Point::new(a1.cos(), a1.sin()) * r)
                    }
                    Some(WithAnchor::Corner(c)) => Some(center + on_circle(*c)),
                    Some(_) => None,
                };
                if let Some(named) = named {
                    let just = plan.corner.map_or(Point::ZERO, on_circle);
                    target = Some((self.eval_pos(pos)?, named + just));
                }
            }
            if let Some((p, named)) = target {
                moved = p - named;
            }
            (center + moved, r, a0, a1)
        };
        let start = start + moved;

        let at = |t: f64| center + Point::new(t.cos(), t.sin()) * r;
        let end = at(a1);
        let arrows = self.arrows_of(obj, false);

        let mut bb = crate::geom::arc_bbox(center, r, a0, a1);
        bb.add(start);
        bb.add(end);
        self.layout_bbox.union(&bb);
        if !style.invis {
            self.bbox
                .union(&painted_bbox(&bb, stroke_half_width(&style)));
        } else {
            self.bbox.union(&bb);
        }
        self.union_text(center, &text);

        let layer = self.layer_of(obj, 0)?;
        self.push_shape(
            Shape::Arc {
                c: center,
                r,
                a0,
                a1,
                cw: drawn_cw,
                arrows,
                style,
                text,
            },
            layer,
        )?;

        // new heading is the tangent at the end point
        let tang = if a1 >= a0 {
            Point::new(-a1.sin(), a1.cos())
        } else {
            Point::new(a1.sin(), -a1.cos())
        };
        // dpic: an arc drawn `to` a point leaves the direction as it was;
        // only a free arc turns it to the tangent where it ends.
        self.dir = if to.is_some() {
            arc_dir
        } else {
            free_exit.unwrap_or(nearest_dir(tang))
        };
        self.pos = end;
        let sh = self.shapes.len() - 1;
        let idx = self.record(PKind::Arc, center, bb, start, end, 0.0, Some(sh));
        self.placed[idx].radius = r;
        self.placed[idx].arc_dirs = if to.is_some() {
            None
        } else {
            Some((entry_dir, self.dir))
        };
        Ok(idx)
    }

    fn arc_cw_of(&self, obj: &Object) -> Option<bool> {
        obj.attrs.iter().rev().find_map(|a| match a {
            Attr::Cw => Some(true),
            Attr::Ccw => Some(false),
            _ => None,
        })
    }

    fn arc_explicit_center(&mut self, obj: &Object) -> ER<Option<Point>> {
        for a in &obj.attrs {
            match a {
                Attr::At(pos) => return Ok(Some(self.eval_pos(pos)?)),
                Attr::With {
                    anchor: WithAnchor::Plain | WithAnchor::Corner(Corner::Center),
                    at,
                } => {
                    return Ok(Some(self.eval_pos(at)?));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    pub(super) fn text_obj(&mut self, obj: &Object) -> ER<usize> {
        let mut text = self.text_of(obj)?;
        if obj.attrs.iter().any(|a| matches!(a, Attr::Opacity(_))) {
            return err("opacity applies only to filled regions");
        }
        // dpic colours a text OBJECT with the same words as a shape: `shaded c`
        // fills the glyphs, `outlined c` strokes their outline, `colored c`
        // does both. A shape's own colour never reaches its attached label.
        if obj.attrs.iter().any(|a| matches!(a, Attr::Color(..))) {
            let st = self.style_of(obj)?;
            for line in &mut text {
                if let Some(c) = &st.stroke {
                    line.stroke = Some(c.clone());
                }
                if let Some(Fill::Color(c)) = &st.fill {
                    line.color = Some(c.clone());
                }
            }
        }
        let dir = self.dir_of(obj);
        let w = self
            .dim(obj, DimKind::Wid)?
            .unwrap_or(self.env_dim(EnvVar::Textwid)?);
        let h = match self.dim(obj, DimKind::Ht)? {
            Some(h) => h,
            None => {
                // The first line takes `textht` (the classic 11 pt at the
                // default); every further line adds its own em, so the lines
                // of a free text stack keep their font size and sit one em
                // apart, as dpic draws them (a height of `textht × n` squeezed
                // every line of a two-line text to 8.7 pt). A styled line
                // scales its share by its fontsize ratio (`"x" fontsize 22`
                // is a 2× line).
                let textht = self.env_dim(EnvVar::Textht)?;
                match text.split_first() {
                    None => textht,
                    Some((first, rest)) => {
                        textht * first.height_factor()
                            + rest
                                .iter()
                                .map(|l| crate::ir::TEXT_EM_IN * l.height_factor())
                                .sum::<f64>()
                    }
                }
            }
        };
        let extent = if horizontal(dir) { w } else { h };
        // dpic: a text object with no `at` is centred ON the current
        // position (a box starts there); the position then moves on by
        // half the text's extent.
        let mut at = self.place_center(obj, dir, 0.0, w, h)?;
        // dpic: justification moves the text object itself, not only its
        // ink. `"P" at X ljust above` is an object whose box starts at X —
        // its centre, the place a label names and the current position
        // all sit half the box plus `textoffset` to the right of and above
        // X. The last `ljust`/`rjust` and the last `above`/`below` among
        // the strings decide. The ink stays where it was drawn.
        let toff = self.env_dim(EnvVar::Textoffset)?;
        // the same reading of the words as for a box (`placement`)
        let plan = placement(obj);
        // `with … at` places the text as written: no move
        let (jh, jv) = match plan.corner.filter(|_| plan.with.is_none()) {
            Some(Corner::W) => (-1.0, 0.0),
            Some(Corner::E) => (1.0, 0.0),
            Some(Corner::S) => (0.0, 1.0),
            Some(Corner::N) => (0.0, -1.0),
            Some(Corner::Sw) => (-1.0, 1.0),
            Some(Corner::Se) => (1.0, 1.0),
            Some(Corner::Nw) => (-1.0, -1.0),
            Some(Corner::Ne) => (1.0, -1.0),
            _ => (0.0, 0.0),
        };
        // dpic: a justified text placed by a corner (`"x" ljust with .w at
        // P`) is not moved by its justification. It stands `textoffset`
        // clear of P on each side the corner names, and its strings are
        // set about its centre line, whatever `above`/`below` said.
        if let Some(WithAnchor::Corner(c)) = plan.with
            && text.iter().any(|l| l.halign != 0 || l.valign != 0)
        {
            let side = corner_offset(*c, 2.0, 2.0);
            at = at - Point::new(side.x * toff, side.y * toff);
            for line in &mut text {
                line.valign = 0;
            }
        }
        let center = at + Point::new(-jh * (w / 2.0 + toff), jv * (h / 2.0 + toff));
        let mut bb = Bbox::new();
        bb.add(center - Point::new(w / 2.0, h / 2.0));
        bb.add(center + Point::new(w / 2.0, h / 2.0));
        self.layout_bbox.union(&bb);
        let mut text_bb = text_object_bbox(at, &text, w, h);
        // a declared width is room the page keeps, where the object sits
        // (dpic: `"A" wid 0.2 at P rjust` reaches 0.2 in left of P)
        if w > 0.0 && !text_bb.is_empty() {
            text_bb.min.x = center.x - w / 2.0;
            text_bb.max.x = center.x + w / 2.0;
        }
        self.bbox.union(&text_bb);
        let layer = self.layer_of(obj, 0)?;
        self.push_shape(
            Shape::Text {
                at,
                text,
                bbox: text_bb,
                w,
                h,
                standalone: true,
                shift: center - at,
            },
            layer,
        )?;
        let half = dir_unit(dir) * (extent / 2.0);
        let start = center - half;
        let end = center + half;
        self.pos = end;
        self.dir = dir;
        let sh = self.shapes.len() - 1;
        Ok(self.record(PKind::Text, center, bb, start, end, 0.0, Some(sh)))
    }

    /// Union an estimated text extent into the drawing bbox, so wide labels and
    /// bare text objects aren't clipped by the SVG viewBox.
    fn union_text(&mut self, center: Point, lines: &[TextLine]) {
        let bb = text_bbox(center, lines);
        self.bbox.union(&bb);
    }

    pub(super) fn block(&mut self, stmts: &[Stmt], obj: &Object) -> ER<usize> {
        let block_text = self.text_of(obj)?;
        let block_fill_opacity = self.style_of(obj)?.fill_opacity;
        // Evaluate the block in a local scope at its own origin. Labels from
        // the containing scope are visible for references such as `$1.start`
        // inside macro-generated blocks, but are not captured as new members.
        let mut sub = State::with_limits(self.limits);
        sub.env = self.env.clone();
        // a block starts in the direction current where it is written
        // (dpic: `up; [line]` draws a vertical line)
        sub.dir = self.dir;
        // shared, not copied: see `crate::vars`
        let frozen = self.vars.freeze();
        sub.vars = crate::vars::Vars::from_frozen(&frozen);
        sub.inherited_base = frozen;
        sub.uninherited.clear();
        sub.export_vars.clear();
        sub.export_frozen.clear();
        sub.macros = self.macros.clone();
        sub.includes = self.includes.clone();
        sub.copy_depth = self.copy_depth;
        sub.rng = self.rng.clone();
        // expose this scope's labels (read-only, absolute coords) to the block
        sub.outer_labels = self.outer_labels.clone();
        for (name, &i) in &self.labels {
            sub.outer_labels.insert(name.clone(), self.detached(i));
        }
        sub.eval_stmts(stmts)?;
        // macros are global (dpic): what the block defined as it ran stays
        self.macros = sub.macros.clone();
        // Variables, parameters and direction changes inside `[ ... ]` are
        // local to the block. Random draws still consume the shared sequence.
        self.rng = sub.rng.clone();
        self.groups += sub.groups;
        self.diagnostics.append(&mut sub.diagnostics);
        self.warnings.append(&mut sub.warnings);
        for note in sub.notes.drain(..) {
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        for (key, val) in std::mem::take(&mut sub.export_frozen) {
            self.vars.insert(key.clone(), val);
            if self.is_inherited(&key) {
                self.export_vars.insert(key);
            }
        }
        for key in &sub.export_vars {
            if let Some(val) = sub.vars.get(key) {
                self.vars.insert(key.clone(), val);
                if self.is_inherited(key) {
                    self.export_vars.insert(key.clone());
                }
            }
        }

        // `[ … ] scaled f` (dpic): the block's geometry grows about its own
        // origin before it is measured and placed; inner labels follow.
        let block_scale = self.scale_of(obj)?;
        if block_scale > 0.0 && (block_scale - 1.0).abs() > 1e-12 {
            for sh in &mut sub.shapes {
                scale_shape_geometry(sh, block_scale);
            }
            for pl in &mut sub.placed {
                scale_placed(pl, block_scale);
            }
            scale_bbox_in_place(&mut sub.layout_bbox, block_scale);
            scale_bbox_in_place(&mut sub.bbox, block_scale);
            if let Some(c) = &mut sub.canvas {
                scale_bbox_in_place(c, block_scale);
            }
        }

        let layout_sub_bb = if sub.layout_bbox.is_empty() {
            let mut b = Bbox::new();
            b.add(Point::ZERO);
            b
        } else {
            sub.layout_bbox
        };
        let local_center = (layout_sub_bb.min + layout_sub_bb.max) * 0.5;
        // dpic: `[ … ] ht h wid w` gives the block that size, around the
        // centre of what it holds (Circuit_macros' Autologix spaces its
        // gates with `[ … ] ht …`); what is drawn inside does not change.
        // A size written before `scaled` is scaled with the block; one
        // written after it is the size as given.
        let last = |k: DimKind| {
            obj.attrs
                .iter()
                .rposition(|a| matches!(a, Attr::Dim(d, _) if *d == k))
        };
        let scaled_at = last(DimKind::Scaled);
        let grown = |at: Option<usize>| {
            if block_scale > 0.0 && at < scaled_at {
                block_scale
            } else {
                1.0
            }
        };
        let w = self
            .dim(obj, DimKind::Wid)?
            .map_or(layout_sub_bb.width(), |v| {
                v.abs() * grown(last(DimKind::Wid))
            });
        let h = self
            .dim(obj, DimKind::Ht)?
            .map_or(layout_sub_bb.height(), |v| {
                v.abs() * grown(last(DimKind::Ht))
            });
        // dpic: the block's box is on the page. A size that reaches past
        // what the block holds reserves that room, as a `move` does.
        let reserves = w > layout_sub_bb.width() + 1e-9 || h > layout_sub_bb.height() + 1e-9;
        let half = Point::new(w / 2.0, h / 2.0);
        let mut layout_sub_bb = Bbox::new();
        layout_sub_bb.add(local_center - half);
        layout_sub_bb.add(local_center + half);

        let dir = self.dir_of(obj);
        let extent = if horizontal(dir) { w } else { h };
        let target = self.block_center(obj, dir, extent, w, h, local_center, &mut sub)?;
        let shift = target - local_center;

        let first_shape = self.shapes.len();
        // raw `command` text written inside the block keeps its place
        // among the block's shapes
        self.raw
            .extend(sub.raw.drain(..).map(|r| crate::ir::RawText {
                before: r.before + first_shape,
                text: r.text,
            }));
        // capture inner labels (translated into parent space) before the block's
        // shapes are moved out, so `B.A` / `last [].Outer` can resolve.
        // Every record once, in order; a label is an index into them.
        let members: HashMap<String, usize> = sub
            .labels
            .iter()
            .map(|(name, &i)| (name.clone(), i))
            .collect();
        let children: Vec<Placed> = (0..sub.placed.len())
            .map(|i| {
                let mut pl = sub.detached(i);
                rebase_placed(&mut pl, shift, first_shape);
                pl
            })
            .collect();
        let layer_shift =
            self.layer_shift_for(obj, sub.shape_layers.iter().copied().max().unwrap_or(0))?;
        // scene export: splice the block's own (inner) block table in, shifting
        // shape and block indices into parent space. This block's record is
        // created below once the child range is known, at index `this_block`;
        // parentless inner blocks become its direct children.
        let block_base = self.blocks.len();
        let this_block = block_base + sub.blocks.len();
        self.blocks
            .extend(sub.blocks.into_iter().map(|b| BlockInfo {
                shapes: (b.shapes.0 + first_shape, b.shapes.1 + first_shape),
                parent: b.parent.map(|p| p + block_base).or(Some(this_block)),
                ..b
            }));
        for (((((mut sh, layer), class), link), span), (label, block)) in sub
            .shapes
            .into_iter()
            .zip(sub.shape_layers)
            .zip(sub.shape_classes)
            .zip(sub.shape_links)
            .zip(sub.shape_spans)
            .zip(sub.shape_labels.into_iter().zip(sub.shape_blocks))
        {
            translate_shape(&mut sh, shift);
            if let Some(opacity) = block_fill_opacity {
                multiply_shape_fill_opacity(&mut sh, opacity);
            }
            self.push_shape(sh, layer + layer_shift)?;
            *self.shape_classes.last_mut().unwrap() = class;
            *self.shape_links.last_mut().unwrap() = link;
            // inner objects carry their own statement spans through the merge
            *self.shape_spans.last_mut().unwrap() = span;
            *self.shape_labels.last_mut().unwrap() = label;
            *self.shape_blocks.last_mut().unwrap() =
                block.map(|b| b + block_base).or(Some(this_block));
        }
        if reserves {
            let style = Style {
                invis: true,
                invis_bounds: true,
                ..Style::default()
            };
            self.push_shape(
                Shape::Box {
                    c: target,
                    w,
                    h,
                    rad: 0.0,
                    style,
                    text: Vec::new(),
                },
                layer_shift,
            )?;
            *self.shape_blocks.last_mut().unwrap() = Some(this_block);
            self.bbox.add(target - half);
            self.bbox.add(target + half);
        }
        // The block's child shapes occupy [first_shape, child_end); captured
        // before the block's own centred label (pushed below) so a `stagger`
        // fans across the members, not the title.
        let child_end = self.shapes.len();
        if let Some(c) = sub.canvas {
            // like variables, `canvas` is global: a block's setting wins,
            // translated into parent space with the rest of its geometry
            let mut bb = Bbox::new();
            bb.add(c.min + shift);
            bb.add(c.max + shift);
            self.canvas = Some(bb);
        }
        let shape = if self.shapes.len() > first_shape {
            Some(first_shape)
        } else {
            None
        };
        let mut bb = Bbox::new();
        bb.add(layout_sub_bb.min + shift);
        bb.add(layout_sub_bb.max + shift);
        self.layout_bbox.union(&bb);
        if !sub.bbox.is_empty() {
            let mut visible_bb = Bbox::new();
            visible_bb.add(sub.bbox.min + shift);
            visible_bb.add(sub.bbox.max + shift);
            self.bbox.union(&visible_bb);
        }
        let block_text_bb = text_bbox(target, &block_text);
        self.bbox.union(&block_text_bb);
        if has_visible_text(&block_text) {
            let layer = self.layer_of(obj, 0)?;
            self.push_shape(
                Shape::Text {
                    at: target,
                    text: block_text,
                    bbox: block_text_bb,
                    w: 0.0,
                    h: 0.0,
                    standalone: false,
                    shift: Point::ZERO,
                },
                layer,
            )?;
        }

        let half = dir_unit(dir) * (extent / 2.0);
        let start = target - half;
        let end = target + half;
        self.pos = end;
        self.dir = dir;
        let idx = self.record(PKind::Block, target, bb, start, end, 0.0, shape);
        self.placed[idx].members = members;
        self.placed[idx].children = std::sync::Arc::new(children);
        if child_end > first_shape {
            self.placed[idx].block_shapes = Some((first_shape, child_end));
        }
        // scene export: record the block itself (skipped when empty — an
        // empty block has nothing to group and nothing referenced it above).
        if child_end > first_shape || self.blocks.len() > block_base {
            debug_assert_eq!(self.blocks.len(), this_block);
            self.blocks.push(BlockInfo {
                label: None,
                shapes: (first_shape, child_end),
                parent: None,
                span: match &obj.call_site {
                    Some(site) => Some(site.span.clone()),
                    None => obj.span.clone(),
                },
                call: obj.call_site.as_ref().map(|site| site.call.clone()),
            });
            self.placed[idx].block = Some(this_block);
        }
        // named places defined inside the block, in parent space; those at
        // the block's top level belong to it (if it was recorded above)
        let own_block = self.placed[idx].block;
        self.places.extend(sub.places.into_iter().map(|mut p| {
            p.at = p.at + shift;
            p.block = p.block.map(|b| b + block_base).or(own_block);
            p
        }));
        Ok(idx)
    }

    /// `Label: m(…)` on a flat macro call (DECISIONS E3): evaluate the
    /// expansion in place — positions, direction and every object exactly
    /// as the unlabelled call — then name the group it drew with a
    /// synthetic block record (bbox = the union of the group's geometry,
    /// members = the labels the expansion defined).
    pub(super) fn labelled_call(
        &mut self,
        label: &Label,
        body: &[Stmt],
        span: Option<&Span>,
        call_site: Option<&crate::lexer::CallSite>,
    ) -> ER<()> {
        let key = self.label_key(label)?;
        let placed_base = self.placed.len();
        let first_shape = self.shapes.len();
        let block_base = self.blocks.len();
        let places_base = self.places.len();
        // the labels this call binds directly (nested calls keep their own)
        self.group_frames.push(HashMap::new());
        // the group's own layout extent, measured like a block's
        let outer_layout = std::mem::take(&mut self.layout_bbox);
        let result = self.eval_stmts(body);
        let group_layout = std::mem::replace(&mut self.layout_bbox, outer_layout);
        self.layout_bbox.union(&group_layout);
        let frame = self.group_frames.pop().unwrap_or_default();
        result?;
        // a group is a record like a shape: it counts toward the budget
        self.groups += 1;
        if self.shapes.len().saturating_add(self.groups) > self.limits.max_shapes {
            return err(format!(
                "drawing exceeded {} shapes (labelled macro calls count toward the budget)",
                self.limits.max_shapes
            ));
        }

        // objects drawn (named places are bookkeeping, not objects)
        let drawn: Vec<usize> = (placed_base..self.placed.len())
            .filter(|&i| {
                let pl = &self.placed[i];
                !(pl.kind == PKind::Text && pl.shape.is_none())
            })
            .collect();
        let (Some(&first), Some(&last)) = (drawn.first(), drawn.last()) else {
            let name = call_site.map_or("the macro", |c| c.call.name.as_str());
            let mut d = Diagnostic::new(
                "label_on_empty_call",
                format!("label `{key}` on a macro that draws nothing"),
            )
            .found(key.clone())
            .hint(format!(
                "`{name}` draws no object for the label to name; label a place \
                 inside the macro instead, or drop the label"
            ));
            if let Some(s) = span {
                d = d.at(s.clone());
            }
            return Err(diag_error(d));
        };
        let mut bb = group_layout;
        if bb.is_empty() {
            for &i in &drawn {
                bb.union(&self.placed[i].bbox);
            }
        }
        let center = (bb.min + bb.max) * 0.5;
        let (start, end) = (self.placed[first].start, self.placed[last].end);
        let mut members: Vec<(String, usize)> = frame.into_iter().collect();
        members.sort_unstable_by_key(|&(_, i)| i);
        let child_end = self.shapes.len();
        let shape = (child_end > first_shape).then_some(first_shape);
        let idx = self.record(PKind::Block, center, bb, start, end, 0.0, shape);
        self.placed[idx].synthetic = true;
        self.placed[idx].group_members = members;
        if child_end > first_shape {
            self.placed[idx].block_shapes = Some((first_shape, child_end));
        }
        // scene export: a block record over the group's shapes, adopting the
        // parentless blocks, shapes and places the expansion produced
        if child_end > first_shape || self.blocks.len() > block_base {
            let this_block = self.blocks.len();
            for b in &mut self.blocks[block_base..] {
                b.parent = b.parent.or(Some(this_block));
            }
            for slot in &mut self.shape_blocks[first_shape..child_end] {
                *slot = slot.or(Some(this_block));
            }
            for p in &mut self.places[places_base..] {
                p.block = p.block.or(Some(this_block));
            }
            self.blocks.push(BlockInfo {
                label: Some(key.clone()),
                shapes: (first_shape, child_end),
                parent: None,
                span: match call_site {
                    Some(site) => Some(site.span.clone()),
                    None => span.cloned(),
                },
                call: call_site.map(|site| site.call.clone()),
            });
            self.placed[idx].block = Some(this_block);
        }
        self.bind_label(key, idx);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        kind: PKind,
        center: Point,
        bbox: Bbox,
        start: Point,
        end: Point,
        thick: f64,
        shape: Option<usize>,
    ) -> usize {
        let idx = self.placed.len();
        // `.thick` reads what the object was drawn with (a block has no
        // line of its own: its `shape` is its first child's)
        let thick = shape
            .filter(|_| kind != PKind::Block)
            .and_then(|s| self.shapes.get(s))
            .and_then(shape_thick)
            .unwrap_or(thick);
        self.placed.push(Placed {
            kind,
            center,
            bbox,
            start,
            end,
            thick,
            points: Vec::new(),
            radius: 0.0,
            box_rad: 0.0,
            line_wid: 0.0,
            line_ht: 0.0,
            closed_path: false,
            layer: shape
                .and_then(|s| self.shape_layers.get(s).copied())
                .unwrap_or(0),
            shape,
            members: HashMap::new(),
            point: false,
            arrow: false,
            arc_dirs: None,
            children: Default::default(),
            block_shapes: None,
            block: None,
            synthetic: false,
            group_members: Vec::new(),
        });
        idx
    }

    /// Bind `key` to `placed[idx]` in this scope, and as a direct member of
    /// the innermost labelled call being evaluated, if any.
    pub(super) fn bind_label(&mut self, key: String, idx: usize) {
        if let Some(frame) = self.group_frames.last_mut() {
            frame.insert(key.clone(), idx);
        }
        self.labels.insert(key, idx);
    }

    /// A copy of `placed[idx]` that stands on its own outside this state:
    /// a labelled-call group's index members become `members` (recursively
    /// for nested groups, so the cost is the group's own subtree). Used
    /// where records cross into or out of a `[ ]` block.
    pub(super) fn detached(&self, idx: usize) -> Placed {
        let mut pl = self.placed[idx].clone();
        if !pl.group_members.is_empty() {
            let mut children = Vec::with_capacity(pl.group_members.len());
            for (name, i) in std::mem::take(&mut pl.group_members) {
                pl.members.insert(name, children.len());
                children.push(self.detached(i));
            }
            pl.children = std::sync::Arc::new(children);
        }
        pl
    }

    fn push_shape(&mut self, shape: Shape, layer: i32) -> ER<()> {
        if self.shapes.len() >= self.limits.max_shapes {
            return err(format!(
                "drawing exceeded {} shapes",
                self.limits.max_shapes
            ));
        }
        self.shapes.push(shape);
        self.shape_layers.push(layer);
        self.shape_classes.push(None);
        self.shape_links.push(None);
        self.shape_spans.push(self.current_span.clone());
        self.shape_labels.push(None);
        self.shape_blocks.push(None);
        Ok(())
    }

    fn layer_of(&mut self, obj: &Object, current: i32) -> ER<i32> {
        let mut layer = current;
        for a in &obj.attrs {
            if let Attr::Behind(place) = a {
                let target = self.resolve_obj(place)?;
                if layer >= target.layer {
                    layer = target.layer - 1;
                }
            }
        }
        Ok(layer)
    }

    fn layer_shift_for(&mut self, obj: &Object, current_max: i32) -> ER<i32> {
        Ok(self.layer_of(obj, current_max)? - current_max)
    }
}

/// The point of an open object that `with .corner at P` puts on P.
fn open_anchor(pts: &[Point], corner: Corner, closed: bool) -> Point {
    match corner {
        Corner::Start => pts[0],
        Corner::End => *pts.last().unwrap(),
        _ if closed => {
            let mut bb = Bbox::new();
            for p in pts {
                bb.add(*p);
            }
            let (lo, hi) = (bb.min, bb.max);
            let mid = (lo + hi) * 0.5;
            match corner {
                Corner::N => Point::new(mid.x, hi.y),
                Corner::S => Point::new(mid.x, lo.y),
                Corner::E => Point::new(hi.x, mid.y),
                Corner::W => Point::new(lo.x, mid.y),
                Corner::Ne => hi,
                Corner::Se => Point::new(hi.x, lo.y),
                Corner::Nw => Point::new(lo.x, hi.y),
                Corner::Sw => lo,
                _ => mid,
            }
        }
        _ => open_path_corner(pts, corner),
    }
}
