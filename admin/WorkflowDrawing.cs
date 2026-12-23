// The workflow as a picture: the states under each other, and the transitions as numbered arrows between them.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Linq;
using System.Windows.Forms;

namespace PdmLite
{
    public class WorkflowDrawing : Control
    {
        class Arrow
        {
            public object Transition;
            public int Number, From, To, Lane;
            public bool Straight, Left;
            public float Start, End;
        }

        const int Pitch = 74, BoxHigh = 46, BoxWide = 150, LaneWide = 24, Edge = 14;

        readonly Theme _theme;
        List<object> _states = new List<object>(), _transitions = new List<object>();
        object _chosen;
        float _s = 1;
        readonly List<KeyValuePair<Rectangle, object>> _spots = new List<KeyValuePair<Rectangle, object>>();

        /// <summary>A state or transition was clicked.</summary>
        public Action<object> Picked;

        public WorkflowDrawing(Theme theme)
        {
            _theme = theme;
            BackColor = theme.Back;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }

        /// <summary>The states and transitions in use, in their order.</summary>
        public void Draw(List<object> states, List<object> transitions, object chosen, float scale)
        {
            _states = states;
            _transitions = transitions;
            _chosen = chosen;
            _s = scale;
            Size = Wanted();
            Invalidate();
        }

        int P(float units) { return (int)Math.Round(units * _s); }

        List<Arrow> Arrows()
        {
            List<int> ids = _states.ConvertAll(state => Json.Int(state, "id"));
            List<Arrow> arrows = new List<Arrow>();
            for (int i = 0; i < _transitions.Count; i++)
            {
                object t = _transitions[i];
                Arrow arrow = new Arrow { Transition = t, Number = i + 1, From = ids.IndexOf(Json.Int(t, "from")), To = ids.IndexOf(Json.Int(t, "to")) };
                if (arrow.From < 0 || arrow.To < 0) continue;
                // Down on the right and back up on the left. A step to the next state goes straight down.
                arrow.Straight = arrow.To == arrow.From + 1 && !arrows.Any(a => a.Straight && a.From == arrow.From);
                arrow.Left = arrow.To < arrow.From;
                arrows.Add(arrow);
            }
            // Short ones nearest the boxes; two share a lane only if they never run side by side.
            foreach (bool left in new[] { true, false })
            {
                List<Arrow> placed = new List<Arrow>();
                foreach (Arrow arrow in arrows.Where(a => !a.Straight && a.Left == left).OrderBy(a => Math.Abs(a.To - a.From)).ThenBy(a => Math.Min(a.From, a.To)))
                {
                    int lane = 0;
                    while (placed.Any(o => o.Lane == lane && Math.Min(o.From, o.To) <= Math.Max(arrow.From, arrow.To) && Math.Min(arrow.From, arrow.To) <= Math.Max(o.From, o.To))) lane++;
                    arrow.Lane = lane;
                    placed.Add(arrow);
                }
            }
            return arrows;
        }

        static int Lanes(List<Arrow> arrows, bool left)
        {
            return arrows.Where(a => !a.Straight && a.Left == left).Select(a => a.Lane + 1).DefaultIfEmpty(0).Max();
        }

        Size Wanted()
        {
            List<Arrow> arrows = Arrows();
            return new Size(P(2 * Edge + BoxWide + LaneWide * (Lanes(arrows, true) + Lanes(arrows, false))),
                P(2 * Edge + Math.Max(0, _states.Count - 1) * Pitch + BoxHigh));
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Ui.Guard(delegate { Paint(e.Graphics); });
        }

        new void Paint(Graphics g)
        {
            g.Clear(_theme.Back);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            _spots.Clear();
            List<Arrow> arrows = Arrows();
            int x = P(Edge + LaneWide * Lanes(arrows, true)), wide = P(BoxWide), high = P(BoxHigh);
            Func<int, int> top = i => P(Edge + i * Pitch);

            // Where each end meets its box, spread over the box's side so that no two meet in one point.
            foreach (bool left in new[] { true, false })
                for (int state = 0; state < _states.Count; state++)
                {
                    int at = state;
                    var ends = arrows.Where(a => !a.Straight && a.Left == left && a.From == at).Select(a => new { Arrow = a, IsStart = true, Other = a.To })
                        .Concat(arrows.Where(a => !a.Straight && a.Left == left && a.To == at).Select(a => new { Arrow = a, IsStart = false, Other = a.From }))
                        .OrderBy(end => end.Other).ToList();
                    for (int i = 0; i < ends.Count; i++)
                    {
                        float y = top(at) + high * (i + 1f) / (ends.Count + 1);
                        if (ends[i].IsStart) ends[i].Arrow.Start = y;
                        else ends[i].Arrow.End = y;
                    }
                }

            // The chosen one last, so that it lies on top.
            foreach (Arrow arrow in arrows.OrderBy(a => a.Transition == _chosen ? 1 : 0))
            {
                bool chosen = arrow.Transition == _chosen;
                Color colour = chosen ? _theme.Accent : _theme.Faint;
                PointF[] line;
                PointF mark;
                if (arrow.Straight)
                {
                    float middle = x + wide / 2f;
                    line = new[] { new PointF(middle, top(arrow.From) + high), new PointF(middle, top(arrow.To)) };
                    mark = new PointF(middle, (line[0].Y + line[1].Y) / 2 - P(2));
                }
                else
                {
                    float side = arrow.Left ? x : x + wide;
                    float lane = side + (arrow.Left ? -1 : 1) * P(LaneWide * arrow.Lane + LaneWide / 2 + 3);
                    line = new[] { new PointF(side, arrow.Start), new PointF(lane, arrow.Start), new PointF(lane, arrow.End), new PointF(side, arrow.End) };
                    mark = new PointF(lane, (arrow.Start + arrow.End) / 2);
                }
                using (Pen pen = new Pen(colour, chosen ? P(3) : Math.Max(1, P(1.4f))))
                using (AdjustableArrowCap head = new AdjustableArrowCap(chosen ? 3f : 4.5f, chosen ? 3f : 4.5f))
                {
                    pen.CustomEndCap = head;
                    g.DrawLines(pen, line);
                }
                Rectangle circle = new Rectangle((int)mark.X - P(10), (int)mark.Y - P(10), P(20), P(20));
                using (Brush back = new SolidBrush(chosen ? _theme.Selected : _theme.Back)) g.FillEllipse(back, circle);
                using (Pen pen = new Pen(colour, chosen ? 2 : 1)) g.DrawEllipse(pen, circle);
                TextRenderer.DrawText(g, arrow.Number.ToString(), Font, circle, chosen ? _theme.SelectedText : _theme.Text,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
                _spots.Add(new KeyValuePair<Rectangle, object>(circle, arrow.Transition));
            }

            for (int i = 0; i < _states.Count; i++)
            {
                object state = _states[i];
                Rectangle box = new Rectangle(x, top(i), wide, high);
                bool chosen = state == _chosen;
                using (Brush back = new SolidBrush(chosen ? _theme.Selected : _theme.Field)) g.FillRectangle(back, box);
                using (Pen pen = new Pen(chosen ? _theme.Accent : _theme.Edge, chosen ? P(2) : 1)) g.DrawRectangle(pen, box);
                TextFormatFlags centre = TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix;
                TextRenderer.DrawText(g, Json.Text(state, "name"), Font, new Rectangle(box.X + 2, box.Y + P(3), box.Width - 4, high / 2 - P(2)),
                    chosen ? _theme.SelectedText : _theme.Text, centre);
                TextRenderer.DrawText(g, Json.Text(state, "kind") + (i == 0 ? ", start" : ""), Font, new Rectangle(box.X + 2, box.Y + high / 2, box.Width - 4, high / 2 - P(3)),
                    chosen ? _theme.SelectedText : _theme.Faint, centre);
                _spots.Add(new KeyValuePair<Rectangle, object>(box, state));
            }
        }

        protected override void OnMouseClick(MouseEventArgs e)
        {
            base.OnMouseClick(e);
            Ui.Guard(delegate
            {
                for (int i = _spots.Count - 1; i >= 0; i--)
                    if (_spots[i].Key.Contains(e.Location))
                    {
                        if (Picked != null) Picked(_spots[i].Value);
                        return;
                    }
            });
        }
    }
}
