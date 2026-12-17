use super::{
    activity::{Activity, Gesture},
    indexed::{Indexed, Next},
    reference::Reference,
    *,
};
fn h(id: Id, parent: Domain, b: Rect, axis: usize, offset: f64) -> Host {
    let viewport = [b.width(), b.height()];
    let mut content = viewport;
    content[axis] = 20000.;
    let mut off = [0.; 2];
    off[axis] = offset;
    Host {
        id,
        parent,
        bounds: b,
        clip: None,
        viewport,
        content,
        offset: off,
        origin: [0.; 2],
        basis: [1., 0., 0., 1.],
        projective: false,
        travel: [0.; 2],
    }
}
fn base() -> Scene {
    let mut s = Scene::new(rect([0., 0., 100., 100.]));
    s.active = Some(1);
    s.direction = [0, 1];
    for host in [
        h(1, None, s.viewport, 1, 500.),
        h(2, Some(1), rect([10., 130., 90., 170.]), 0, 100.),
        h(3, Some(1), rect([5., 20., 55., 60.]), 0, 100.),
    ] {
        s.hosts.insert(host.id, host);
    }
    s
}
fn box_at(x: f64, y: f64) -> Rect {
    Rect::new(x, y, x + 8., y + 8.)
}

#[test]
fn measured_owner_enters_and_leaves_the_latest_view_without_remeasurement() {
    let mut scene = Scene::new(rect([0., 0., 1440., 840.]));
    scene.hosts.insert(1, h(1, None, scene.viewport, 1, 2624.5));
    scene.active = Some(1);
    scene.direction = [0, 1];
    let mut r = Rig::new(scene);
    // The engine measured a section at content Y=3588 under the older pose.
    r.entry(10, 1, 40., 3588. - 2624.5);
    r.expect(10, Tier::Leading);
    let mut latest = r.scene.clone();
    latest.hosts.get_mut(&1).unwrap().offset[1] = 2836.5;
    r.observe(latest);
    r.expect(10, Tier::Visible);
    let mut reverse = r.scene.clone();
    reverse.hosts.get_mut(&1).unwrap().offset[1] = 2624.5;
    reverse.direction = [0, -1];
    r.observe(reverse);
    r.expect(10, Tier::OtherWarm);
}
struct Rig {
    scene: Scene,
    fast: Indexed,
    owners: BTreeMap<Id, Owner>,
    jobs: BTreeMap<Id, Job>,
    meter: Service,
}
impl Rig {
    fn new(s: Scene) -> Self {
        Self {
            fast: Indexed::new(s.clone()),
            scene: s,
            owners: Default::default(),
            jobs: Default::default(),
            meter: Default::default(),
        }
    }
    fn owner(&mut self, id: Id, domain: Domain, screen: Option<Rect>) {
        let o = Owner {
            domain,
            bounds: screen.map(|b| b + self.scene.bias(domain)),
            epoch: 1,
        };
        self.owners.insert(id, o.clone());
        self.fast.put_owner(id, o);
    }
    fn job(&mut self, id: Id, owners: &[Id], resource: Resource, status: Status) {
        let j = Job {
            age: id,
            owners: owners.to_vec(),
            lifetime: 1,
            content: 1,
            resource,
            status,
        };
        self.update(id, j);
    }
    fn update(&mut self, id: Id, j: Job) {
        self.jobs.insert(id, j.clone());
        self.fast.put_job(id, j);
    }
    fn delete(&mut self, id: Id) {
        self.jobs.remove(&id);
        self.fast.remove_job(id);
    }
    fn entry(&mut self, id: Id, dom: Id, x: f64, y: f64) {
        self.owner(id, Some(dom), Some(box_at(x, y)));
        self.job(id, &[id], 0, Status::Runnable);
    }
    fn observe(&mut self, s: Scene) {
        self.fast.observe(s.clone());
        self.scene = s;
        self.meter.observe(&self.scene);
    }
    fn check(&mut self, resource: Resource) -> Option<Choice> {
        self.fast.settle(usize::MAX);
        let all =
            Reference::new(&self.scene).enumerate(&self.jobs, &self.owners, resource, &self.meter);
        let want = all.values().min_by_key(|c| self.meter.order(**c)).copied();
        assert_eq!(self.fast.next(resource, &self.meter), Next::Selected(want));
        let work = (
            self.fast.stats.classifications,
            self.fast.stats.cold_candidates,
        );
        assert_eq!(self.fast.next(resource, &self.meter), Next::Selected(want));
        assert_eq!(
            work,
            (
                self.fast.stats.classifications,
                self.fast.stats.cold_candidates
            )
        );
        want
    }
    fn expect(&mut self, id: Id, tier: Tier) {
        let c = self.check(0).unwrap();
        assert_eq!((c.id, c.tier), (id, tier));
    }
}
#[test]
fn loader_grants_stop_at_the_nearby_frontier_without_retiring_distant_work() {
    let mut r = Rig::new(base());
    r.entry(20, 2, 20., 139.);
    r.entry(24, 1, 30., 340.);
    let nearest = r.check(0);
    assert_eq!(nearest.unwrap().id, 20);
    assert!(r.fast.nearby_work_pending(0));
    assert_eq!(r.fast.next_near(0, &r.meter), Next::Selected(nearest));
    r.delete(20);
    r.fast.settle(usize::MAX);
    assert!(!r.fast.nearby_work_pending(0));
    assert_eq!(r.fast.next_near(0, &r.meter), Next::Selected(None));
    r.expect(24, Tier::Forward);
}

#[test]
fn idle_page_lead_only_reorders_mounts_before_the_first_gesture() {
    let mut scene = base();
    scene.direction = [0, 0];
    scene.loader = true;
    let mut r = Rig::new(scene.clone());
    r.entry(21, 2, 108., 139.); // both the page and the hidden shelf must move
    r.entry(22, 3, 66., 35.); // a neighbor on an exposed shelf
    r.entry(23, 1, 30., 278.); // another page movement in the same direction
    r.expect(22, Tier::NestedVisible);
    r.delete(22);
    r.expect(21, Tier::NestedWarm);
    scene.loader = false;
    scene.initial_mount_radius = INITIAL_MOUNT_RADIUS_VIEWPORTS;
    r.observe(scene.clone());
    r.expect(23, Tier::NestedVisible);
    r.entry(22, 3, 66., 35.);
    r.expect(22, Tier::NestedVisible);
    r.delete(22);
    let demand = ViewportDemand::new(scene.clone());
    assert_eq!(
        demand.priority(Some(1), [30., 278., 38., 286.]).0,
        Tier::Remote as u8
    );
    scene.initial_mount_radius = 0.;
    r.observe(scene);
    r.expect(21, Tier::NestedWarm);
}

#[test]
fn initial_page_movement_precedes_a_second_gesture_on_a_hidden_shelf() {
    let mut scene = base();
    scene.direction = [0, 0];
    scene.initial_mount_radius = INITIAL_MOUNT_RADIUS_VIEWPORTS;
    scene.hosts.get_mut(&1).unwrap().offset[1] = 0.;
    scene
        .hosts
        .insert(4, h(4, Some(1), rect([10., 830., 90., 870.]), 0, 100.));
    let mut r = Rig::new(scene.clone());
    r.entry(21, 2, 108., 139.); // down a little, then sideways
    r.entry(22, 3, 66., 35.); // sideways in the visible shelf
    r.entry(23, 4, 30., 839.); // straight down
    r.expect(22, Tier::NestedVisible);
    r.delete(22);
    r.expect(23, Tier::NestedVisible);
    r.delete(23);
    r.delete(21);
    r.entry(24, 4, 108., 839.); // a second turn eight screens down
    r.expect(24, Tier::Remote);
    r.entry(21, 2, 108., 139.);
    let demand = ViewportDemand::new(scene.clone());
    assert_eq!(
        demand.priority(Some(4), [30., 839., 38., 847.]).0,
        Tier::Remote as u8
    );
    scene.initial_mount_radius = 0.;
    r.observe(scene);
    r.expect(21, Tier::NestedWarm);
}

#[test]
fn longer_loader_lead_reorders_only_single_axis_mounts() {
    let mut scene = base();
    scene.direction = [0, 0];
    scene.initial_mount_radius = INITIAL_MOUNT_RADIUS_VIEWPORTS;
    scene.hosts.get_mut(&1).unwrap().offset[1] = 0.;
    scene
        .hosts
        .insert(4, h(4, Some(1), rect([10., 2430., 90., 2470.]), 0, 100.));
    let mut r = Rig::new(scene.clone());
    r.entry(21, 2, 108., 139.); // A second gesture on an offscreen shelf.
    r.entry(22, 4, 30., 2439.);
    r.expect(21, Tier::NestedWarm);
    scene.initial_mount_radius = EXTENDED_MOUNT_RADIUS_VIEWPORTS;
    r.observe(scene.clone());
    r.expect(22, Tier::NestedVisible);
    assert_eq!(
        ViewportDemand::new(scene.clone())
            .priority(Some(4), [30., 2439., 38., 2447.])
            .0,
        Tier::Remote as u8
    );
    scene.initial_mount_radius = 0.;
    r.observe(scene);
    r.expect(21, Tier::NestedWarm);
}

#[test]
fn clipped_nested_bands_donation_and_partial_discovery() {
    let mut r = Rig::new(base());
    r.entry(20, 2, 20., 139.); // current shelf column, reached by page scroll alone
    r.entry(21, 2, 108., 139.); // needs page and horizontal shelf scroll
    r.entry(22, 3, 66., 35.); // needs only the currently visible branch to scroll
    r.entry(23, 1, 30., -65.);
    r.entry(24, 1, 30., 340.); // beyond both the stationary region and mounting lead
    r.expect(20, Tier::Leading);
    r.delete(20);
    r.expect(23, Tier::OtherWarm);
    r.delete(23);
    r.expect(22, Tier::NestedVisible);
    r.delete(22);
    r.expect(21, Tier::NestedWarm);
    r.delete(21);
    r.expect(24, Tier::Forward);
    r.owner(50, Some(3), Some(box_at(25., 25.)));
    // Discovery can run on the nearest mounted anchor before the slot has a footprint.
    r.owner(51, Some(2), None);
    r.job(11, &[51, 50], 0, Status::Runnable);
    r.job(12, &[24, 50], 0, Status::Runnable);
    r.expect(11, Tier::Visible);
    r.delete(11);
    r.expect(12, Tier::Visible);
    r.job(12, &[24], 0, Status::Runnable);
    r.expect(12, Tier::Forward);
}
#[test]
fn parent_motion_prioritizes_exposed_columns_without_changing_tile_demand() {
    let mut scene = base();
    scene.hosts.get_mut(&1).unwrap().travel = [0., 70.];
    let mut r = Rig::new(scene.clone());
    r.entry(10, 3, 14., 25.);
    r.entry(20, 2, 20., 139.);
    r.entry(21, 2, 108., 139.); // requires independent horizontal travel
    r.entry(24, 1, 30., 340.);
    r.entry(25, 1, 30., -140.);
    for (id, tier) in [
        (10, Tier::Visible),
        (20, Tier::Leading),
        (24, Tier::Forward),
        (25, Tier::Reverse),
    ] {
        r.expect(id, tier);
        r.delete(id);
    }
    r.expect(21, Tier::Remote);
    let demand = ViewportDemand::new(scene.clone());
    assert_eq!(
        demand.priority(Some(2), [108., 139., 116., 147.]).0,
        Tier::NestedWarm as u8
    );
    let mut loader = scene.clone();
    loader.loader = true;
    r.observe(loader);
    r.expect(21, Tier::NestedWarm);
    r.observe(scene.clone());
    r.expect(21, Tier::Remote);

    // The same ticket promotes on a measured simultaneous sweep, then
    // resumes ordinary two-gesture speculation at rest.
    let mut both = scene.clone();
    both.hosts.get_mut(&2).unwrap().travel = [30., 0.];
    r.observe(both);
    r.expect(21, Tier::Leading);
    r.observe(scene.clone());
    r.expect(21, Tier::Remote);
    scene.hosts.get_mut(&1).unwrap().travel = [0., 0.];
    scene.direction = [0, 0];
    r.observe(scene);
    r.expect(21, Tier::NestedWarm);
}

#[test]
fn moving_page_replans_nearby_shelves_and_rebuilds_distant_ranks_on_demand() {
    let page = |offset: f64, direction: i8| {
        let mut scene = Scene::new(rect([0., 0., 1280., 760.]));
        scene.active = Some(1);
        scene.direction = [0, direction];
        let mut parent = h(1, None, rect([0., 120., 1280., 760.]), 1, offset);
        parent.content[1] = 30000.;
        parent.travel[1] = 2000. * f64::from(direction);
        scene.hosts.insert(1, parent);
        for row in 0..84 {
            let id = row + 2;
            let y = 554. + f64::from(row) * 345. - offset;
            let shelf = h(id, Some(1), rect([0., y, 1280., y + 255.]), 0, 0.);
            scene.hosts.insert(id, shelf);
        }
        scene
    };
    let mut r = Rig::new(page(0., 1));
    for id in 2..86 {
        let y = r.scene.hosts[&id].bounds.y0 + 100.;
        r.entry(id, id, 48., y);
        r.entry(id + 100, id, 1280., y);
    }
    r.expect(2, Tier::Visible);
    // Jump, then scroll again before the previous ranks have settled.
    r.observe(page(40. * 345., 1));
    let before = r.fast.stats.plans;
    r.observe(page(40. * 345. + 133., 1));
    r.expect(41, Tier::Visible);
    assert!(r.fast.stats.plans - before < 20);
    r.observe(page(8. * 345. + 133., -1));
    r.expect(9, Tier::Visible);
    let mut clipped = r.scene.clone();
    clipped.hosts.get_mut(&9).unwrap().clip = Some(rect([100., 0., 1280., 760.]));
    r.observe(clipped);
    r.expect(10, Tier::Visible);
    // Only a distant first column and the hidden columns remain.
    for id in 2..86 {
        if id != 82 {
            r.delete(id);
        }
    }
    r.expect(82, Tier::Reverse);
    r.delete(82);
    // Reparenting the shelf and scrolling it sideways changes the winner.
    let mut moved = r.scene.clone();
    let shelf = moved.hosts.get_mut(&82).unwrap();
    shelf.parent = None;
    shelf.bounds = rect([0., 120., 1280., 375.]);
    shelf.offset[0] = 1280.;
    r.observe(moved);
    r.expect(182, Tier::Visible);
    r.observe(page(8. * 345. + 133., 0));
    r.expect(109, Tier::NestedVisible);
}

#[test]
fn nested_pane_skips_distant_plans_without_changing_any_near_choice() {
    let page = |offset: f64, dy: f64, left: f64| {
        let mut scene = Scene::new(rect([0., 0., 1200., 900.]));
        scene.active = Some(2);
        scene.direction = [0, dy.signum() as i8];
        let mut outer = h(1, None, scene.viewport, 0, 2000. - left);
        outer.travel = [left - 80., 0.];
        let bounds = rect([left, 100., left + 1024., 800.]);
        let mut pane = h(2, Some(1), bounds, 1, offset);
        pane.content[1] = 7772.;
        pane.travel[1] = dy;
        for host in [outer, pane] {
            scene.hosts.insert(host.id, host);
        }
        for i in 0..21 {
            let id = i + 3;
            let y = 565. + f64::from(i) * 345. - offset;
            let shelf = h(id, Some(2), rect([left, y, left + 1024., y + 255.]), 0, 0.);
            scene.hosts.insert(id, shelf);
        }
        scene
    };
    let mut r = Rig::new(page(0., 1400., 80.));
    for id in 3..24 {
        r.entry(id, id, 128., r.scene.hosts[&id].bounds.y0 + 100.);
        // A separate queue per owner also exposes a lost lower-priority ticket.
        r.job(id + 100, &[id], id as Resource, Status::Runnable);
    }
    r.fast.settle(usize::MAX);
    let before = r.fast.stats.plans;
    for step in (1..=33).chain((0..33).rev()) {
        let offset = 205. * step as f64;
        let dy = (offset - r.scene.hosts[&2].offset[1]).signum() * 1400.;
        // A moving ancestor can carry the entire pane through the viewport.
        let left = [80., 1380., -1160.][step % 3];
        r.observe(page(offset, dy, left));
        r.fast.settle(usize::MAX);
        let mut reference = Reference::new(&r.scene);
        for id in 3..24 {
            let resource = id as Resource;
            let expected = reference
                .enumerate(&r.jobs, &r.owners, resource, &r.meter)
                .remove(&(id + 100))
                .filter(|c| c.tier.near());
            assert_eq!(
                r.fast.next_near(resource, &r.meter),
                Next::Selected(expected)
            );
        }
        r.check(0);
    }
    let plans = r.fast.stats.plans - before;
    assert!(plans < 66 * 16, "rebuilt {plans} shelf plans");
}

#[test]
fn distant_shelf_reenters_only_on_the_measured_sweep_of_two_ancestors() {
    let scene = |travel: f64| {
        let mut s = Scene::new(rect([0., 0., 100., 100.]));
        s.active = Some(2);
        s.direction = [0, 1];
        let mut outer = h(1, None, s.viewport, 0, 1000.);
        outer.travel = [travel, 0.];
        let mut page = h(2, Some(1), rect([350., 0., 450., 100.]), 1, 500.);
        page.travel = [0., 150.];
        let shelf = h(3, Some(2), rect([360., 130., 440., 170.]), 0, 100.);
        for host in [outer, page, shelf] {
            s.hosts.insert(host.id, host);
        }
        s
    };
    let mut r = Rig::new(scene(0.));
    r.entry(8, 3, 370., 139.);
    r.expect(8, Tier::Remote);
    r.observe(scene(5.));
    // Neither endpoint exposes the card. At 80% of the simultaneous
    // movement it reaches (50, 19) inside the viewport.
    r.observe(scene(400.));
    r.expect(8, Tier::Leading);
    // A second observation before settlement must not revive the old ticket.
    r.observe(scene(5.));
    r.observe(scene(6.));
    assert_eq!(r.fast.next(0, &r.meter), Next::Refresh);
    r.expect(8, Tier::Remote);
}

#[test]
fn deferred_shelf_follows_its_new_parent_before_a_distant_search() {
    let mut s = Scene::new(rect([0., 0., 100., 100.]));
    s.active = Some(1);
    s.direction = [0, 1];
    for id in [1, 2] {
        let mut page = h(id, None, s.viewport, 1, 0.);
        page.travel[1] = 10.;
        s.hosts.insert(id, page);
    }
    s.hosts
        .insert(3, h(3, Some(1), rect([0., 580., 100., 620.]), 0, 0.));
    let mut r = Rig::new(s.clone());
    r.entry(8, 3, 10., 590.);
    r.fast.settle(usize::MAX);
    let before = r.fast.stats.plans;
    s.hosts.get_mut(&1).unwrap().travel[1] = 11.;
    r.observe(s.clone());
    s.active = Some(2);
    s.hosts.get_mut(&3).unwrap().parent = Some(2);
    r.observe(s.clone());
    assert_eq!(r.fast.stats.plans, before);
    // Only the new parent's motion changes. No cold query rebuilt the plan.
    s.hosts.get_mut(&2).unwrap().travel[1] = 550.;
    r.observe(s);
    r.expect(8, Tier::Leading);
}

#[test]
fn mount_prediction_requires_an_aligned_single_axis_child_of_the_moving_parent() {
    let mut scene = base();
    scene.hosts.insert(1, h(1, None, scene.viewport, 0, 500.));
    scene.hosts.get_mut(&1).unwrap().travel = [-70., 0.];
    scene.direction = [-1, 0];
    scene
        .hosts
        .insert(3, h(3, Some(1), rect([20., 5., 60., 55.]), 1, 100.));
    let mut r = Rig::new(scene.clone());
    r.entry(30, 3, 35., 66.);
    r.expect(30, Tier::Remote);
    let mut reversed = scene.clone();
    reversed.direction = [1, 0];
    reversed.hosts.get_mut(&1).unwrap().travel = [70., 0.];
    r.observe(reversed);
    r.expect(30, Tier::Remote);

    for change in [
        (|s: &mut Scene| s.direction = [-1, 1]) as fn(&mut Scene),
        |s| s.hosts.get_mut(&1).unwrap().travel = [0., 0.],
        |s| s.hosts.get_mut(&3).unwrap().content[0] += 10.,
        |s| s.hosts.get_mut(&1).unwrap().basis[2] = 0.25,
        |s| s.hosts.get_mut(&3).unwrap().projective = true,
        |s| s.hosts.get_mut(&3).unwrap().parent = None,
    ] {
        let mut next = scene.clone();
        change(&mut next);
        r.observe(next);
        r.expect(30, Tier::NestedVisible);
    }
}

#[test]
fn queued_extent_follows_two_later_rows_through_a_jump_and_reversal() {
    let mut r = Rig::new(base());
    r.owner(10, Some(1), Some(box_at(10., 900.)));
    r.owner(11, Some(1), Some(box_at(10., 220.)));
    r.owner(12, Some(1), Some(box_at(10., 520.)));
    r.job(1, &[10, 11, 12], 0, Status::Runnable);
    r.entry(3, 1, 10., 15.);
    let home = r.scene.clone();
    r.expect(3, Tier::Visible);
    for offset in [200., 500., 200.] {
        let mut next = home.clone();
        next.hosts.get_mut(&1).unwrap().offset[1] += offset;
        r.observe(next);
        r.expect(1, Tier::Visible);
    }
    r.observe(home);
    r.expect(3, Tier::Visible);
    r.delete(3);
    assert_eq!(r.check(0).unwrap().id, 1);
}
#[test]
fn previous_loser_promotes_on_jump_and_demotes_on_reversal() {
    let mut r = Rig::new(base());
    r.entry(5, 1, 10., 10.);
    r.entry(6, 1, 10., 530.);
    r.entry(7, 1, 10., 470.);
    r.entry(8, 1, 10., 607.);
    r.expect(5, Tier::Visible);
    let mut s = r.scene.clone();
    s.hosts.get_mut(&1).unwrap().offset[1] += 500.;
    for h in [2, 3] {
        let host = s.hosts.get_mut(&h).unwrap();
        host.bounds = host.bounds + Vec2::new(0., -500.);
    }
    r.observe(s);
    assert_eq!(r.fast.next(0, &r.meter), Next::Refresh);
    r.fast.settle(1);
    assert_eq!(r.fast.next(0, &r.meter), Next::Refresh);
    r.expect(6, Tier::Visible);
    r.delete(6);
    r.expect(8, Tier::Leading);
    let mut s = r.scene.clone();
    s.direction = [0, -1];
    r.observe(s);
    r.expect(7, Tier::Leading);
    let mut s = r.scene.clone();
    s.direction = [0, 0];
    r.observe(s);
    r.expect(8, Tier::OtherWarm);
}
#[test]
fn intermediate_clips_and_teardown_recompute_donations() {
    let mut r = Rig::new(base());
    r.entry(9, 3, 14., 25.);
    r.entry(10, 1, 20., 110.);
    r.expect(9, Tier::Visible);
    let mut s = r.scene.clone();
    s.hosts.get_mut(&3).unwrap().clip = Some(box_at(90., 80.));
    r.observe(s);
    r.expect(10, Tier::Leading);
    let mut s = r.scene.clone();
    s.hosts.remove(&3);
    r.observe(s);
    r.expect(10, Tier::Leading);
    let mut s = r.scene.clone();
    s.hosts
        .insert(3, h(3, Some(1), rect([5., 20., 55., 60.]), 0, 100.));
    r.observe(s);
    r.expect(9, Tier::Visible);
}
#[test]
fn observed_diagonal_requires_one_common_instant() {
    let mut s = base();
    s.active = None;
    s.direction = [0, 0];
    s.safety = 0.;
    s.reverse = 0.;
    s.hosts.get_mut(&2).unwrap().bounds = rect([10., 105., 50., 145.]);
    s.hosts.get_mut(&2).unwrap().travel = [80., 0.];
    s.hosts.get_mut(&1).unwrap().travel = [0., 100.];
    let mut r = Rig::new(s);
    r.entry(2, 2, 62., 118.);
    r.entry(1, 2, 115., 198.);
    r.expect(2, Tier::Leading);
    r.delete(2);
    r.expect(1, Tier::Remote);
    // The parent can reach the shelf only near the end. Its exposed columns
    // have already moved, so the envelope corner is impossible.
    let mut s = r.scene.clone();
    s.hosts.get_mut(&2).unwrap().bounds = rect([10., 181., 50., 221.]);
    r.observe(s);
    r.delete(1);
    r.entry(3, 2, 10., 183.);
    r.expect(3, Tier::Remote);
}
#[test]
fn physical_ownership_momentum_autoplay_recenter_and_expiry() {
    let mut s = base();
    let mut a = Activity::with_tail(100.);
    let mut pos: BTreeMap<_, _> = s.hosts.iter().map(|(&i, h)| (i, h.offset)).collect();
    a.update(&s, &pos, &[], 0.);
    let mut observe = |s: &Scene, p: &BTreeMap<Id, [f64; 2]>, g: &[Gesture], t: f64| {
        a.update(s, p, g, t);
        a.project(
            s.clone(),
            t,
            PreparationPolicy {
                horizon_ms: 200.,
                max_viewports: 0.25,
                ..PreparationPolicy::default()
            },
        )
    };
    pos.get_mut(&1).unwrap()[1] += 20.;
    let next = observe(
        &s,
        &pos,
        &[Gesture {
            host: Some(1),
            delta: [0., 20.],
        }],
        10.,
    );
    assert_eq!(next.active, Some(1));
    assert_eq!(next.direction, [0, 1]);
    assert_eq!(next.hosts[&1].travel[1], s.hosts[&1].viewport[1] * 0.25);
    pos.get_mut(&2).unwrap()[0] += 9.;
    pos.get_mut(&1).unwrap()[1] += 10.;
    let next = observe(&s, &pos, &[], 30.);
    assert_eq!(next.active, Some(1));
    assert_eq!(next.hosts[&2].travel, [0., 0.]);
    assert!(next.hosts[&1].travel[1] > 0.);
    pos.get_mut(&2).unwrap()[0] -= 12.;
    let next = observe(
        &s,
        &pos,
        &[Gesture {
            host: Some(2),
            delta: [-12., 0.],
        }],
        40.,
    );
    assert_eq!(next.active, Some(2));
    assert_eq!(next.direction, [-1, 0]);
    assert!(next.hosts[&1].travel[1] > 0.);
    pos.get_mut(&2).unwrap()[0] += 450.;
    s.hosts.get_mut(&2).unwrap().origin[0] -= 300.;
    let next = observe(&s, &pos, &[], 50.);
    assert_eq!(next.hosts[&2].travel, [0., 0.]);
    let next = observe(&s, &pos, &[], 200.);
    assert_eq!(next.direction, [0, 0]);
}
#[test]
fn nested_gesture_tracks_the_host_that_moved() {
    // Both hosts have room in the gesture direction.
    for delayed in [false, true] {
        let mut scene = base();
        scene.hosts.get_mut(&2).unwrap().content[1] = 1000.;
        let mut activity = Activity::with_tail(100.);
        let mut offsets: BTreeMap<_, _> =
            scene.hosts.iter().map(|(&id, h)| (id, h.offset)).collect();
        activity.update(&scene, &offsets, &[], 0.);
        let gesture = [Gesture {
            host: Some(2),
            delta: [0., 40.],
        }];
        if delayed {
            activity.update(&scene, &offsets, &gesture, 10.);
            assert_eq!(activity.active_at(10.), Some(2));
            assert_eq!(activity.active_at(111.), Some(1));
        }
        let mut observe = |s: &Scene, p: &BTreeMap<_, _>, g: &[Gesture], t| {
            activity.update(s, p, g, t);
            activity.project(s.clone(), t, PreparationPolicy::with_horizon_ms(200.))
        };
        let shift = |s: &mut Scene, p: &mut BTreeMap<_, _>, id, y: f64| {
            let h = s.hosts.get_mut(&id).unwrap();
            h.offset[1] += y;
            p.insert(id, h.offset);
        };
        shift(&mut scene, &mut offsets, 1, 40.);
        let next = observe(&scene, &offsets, if delayed { &[] } else { &gesture }, 20.);
        assert_eq!(next.active, Some(1));
        assert_eq!(next.direction, [0, 1]);
        assert_eq!(next.hosts[&2].travel, [0., 0.]);
        shift(&mut scene, &mut offsets, 1, 7.);
        assert!(observe(&scene, &offsets, &[], 30.).hosts[&1].travel[1] > 0.);

        // A reversal supersedes an unconfirmed wheel even if a late positive
        // parent offset arrives at the same time as the new negative input.
        observe(&scene, &offsets, &gesture, 40.);
        shift(&mut scene, &mut offsets, 1, 2.);
        let reverse = [Gesture {
            host: Some(2),
            delta: [0., -10.],
        }];
        scene.hosts.get_mut(&2).unwrap().origin[1] = -20.;
        observe(&scene, &offsets, &reverse, 45.);
        shift(&mut scene, &mut offsets, 2, -10.);
        let next = observe(&scene, &offsets, &[], 50.);
        assert_eq!((next.active, next.direction), (Some(2), [0, -1]));

        // The child consumes the start of the wheel and hits its limit;
        // the parent takes the rest in the same or following offset sample.
        shift(&mut scene, &mut offsets, 2, -10.);
        if !delayed {
            shift(&mut scene, &mut offsets, 1, -8.);
        }
        let mut next = observe(&scene, &offsets, &[], 60.);
        if delayed {
            assert_eq!(next.active, Some(2));
            shift(&mut scene, &mut offsets, 1, -8.);
            next = observe(&scene, &offsets, &[], 65.);
        }
        assert_eq!((next.active, next.direction), (Some(1), [0, -1]));
        assert!(next.hosts[&2].travel[1] < 0.);
        assert_eq!(observe(&scene, &offsets, &[], 190.).direction, [0, 0]);
    }
}

#[test]
fn blocked_work_gpu_revisions_and_runtime_branch_replacement() {
    let mut r = Rig::new(base());
    r.owner(1, Some(3), Some(box_at(17., 26.)));
    r.owner(2, Some(1), Some(box_at(25., 300.)));
    r.job(10, &[1], 0, Status::Waiting(Wake::Measurement(81)));
    r.job(11, &[1], 1, Status::Submitted(81));
    r.job(12, &[2], 0, Status::Runnable);
    r.expect(12, Tier::Forward);
    assert!(r.check(1).is_none());
    let mut measurement = r.jobs[&10].clone();
    assert!(!measurement.wake(1, 1, Wake::Measurement(80)));
    assert!(measurement.wake(1, 1, Wake::Measurement(81)));
    r.update(10, measurement);
    r.expect(10, Tier::Visible);
    // The conditional now chooses a different branch. The previous submitted
    // identity cannot publish into the reused node even if the token matches.
    let mut gpu = r.jobs[&11].clone();
    gpu.status = Status::Retired;
    r.update(11, gpu.clone());
    assert!(!gpu.wake(1, 1, Wake::Fence(81)));
    gpu.lifetime += 1;
    gpu.content += 1;
    gpu.status = Status::Submitted(81);
    assert!(!gpu.wake(1, 2, Wake::Fence(81)));
    assert!(!gpu.wake(2, 1, Wake::Fence(81)));
    assert!(gpu.wake(2, 2, Wake::Fence(81)));
    assert_eq!(gpu.status, Status::Ready);
    r.delete(10);
    r.job(13, &[1], 0, Status::Failed(Failure::MissingProducer));
    r.expect(12, Tier::Forward);
    r.delete(12);
    assert!(r.check(0).is_none());
}
#[test]
fn visible_scrollers_take_bounded_turns_and_share_one_measurement_job() {
    let mut r = Rig::new(base());
    r.entry(10, 1, 20., 40.);
    r.entry(11, 1, 20., 40.);
    r.entry(20, 3, 20., 40.);
    r.entry(21, 3, 20., 40.);
    r.owner(90, None, Some(box_at(20., 40.)));
    r.job(30, &[90], 0, Status::Runnable);
    r.job(40, &[10, 20], 0, Status::Runnable);

    let take = |r: &mut Rig, id: Id, host: Domain| {
        let c = r.check(0).unwrap();
        assert_eq!((c.id, c.host, c.tier), (id, host, Tier::Visible));
        r.meter.charge(c.tier, c.host, 100);
        r.delete(c.id);
    };
    r.meter.begin_grant();
    take(&mut r, 10, Some(1));
    r.expect(11, Tier::Visible);
    r.meter.begin_grant();
    r.expect(20, Tier::Visible);
    // An interrupted grant that only inspected a ticket spent no turn.
    r.meter.begin_grant();
    take(&mut r, 20, Some(3));
    take(&mut r, 21, Some(3));
    take(&mut r, 40, Some(3));
    r.meter.begin_grant();
    take(&mut r, 30, None);
    take(&mut r, 11, Some(1));
    assert!(r.check(0).is_none());
}

#[test]
fn visible_turn_rechecks_nested_clip_and_runnable_state_between_choices() {
    let mut r = Rig::new(base());
    r.entry(10, 3, 20., 35.);
    r.entry(11, 3, 22., 35.);
    r.entry(20, 1, 25., 35.);
    let c = r.check(0).unwrap();
    r.meter.charge(c.tier, c.host, 100);
    r.delete(c.id);
    r.expect(11, Tier::Visible);
    let mut next = r.scene.clone();
    next.hosts.get_mut(&3).unwrap().clip = Some(box_at(45., 52.));
    r.observe(next);
    r.expect(20, Tier::Visible);
    r.update(
        20,
        Job {
            status: Status::Waiting(Wake::Settlement(4)),
            ..r.jobs[&20].clone()
        },
    );
    assert_ne!(r.check(0).unwrap().tier, Tier::Visible);
    r.delete(11);
    assert!(r.check(0).is_none());
    assert!(r.fast.signal(20, 1, 1, Wake::Settlement(4)));
    r.jobs.get_mut(&20).unwrap().status = Status::Runnable;
    r.expect(20, Tier::Visible);
}

#[test]
fn service_is_charged_in_microseconds_and_idle_work_drains() {
    let mut r = Rig::new(base());
    r.entry(4, 1, 20., 400.);
    r.entry(5, 1, 20., -300.);
    let mut total = [0; 2];
    for tick in 0..120 {
        let c = r.check(0).unwrap();
        let n = [100, 200, 300][tick % 3];
        let lane = usize::from(c.tier == Tier::Reverse);
        total[lane] += n;
        r.meter.charge(c.tier, c.host, n);
    }
    assert!((total[0] as i64 - 2 * total[1] as i64).abs() <= 600);
    r.meter = Service::new([1, 1], 2000);
    let mut counts = [0; 2];
    for _ in 0..20 {
        let c = r.check(0).unwrap();
        counts[usize::from(c.tier == Tier::Reverse)] += 1;
        r.meter.charge(c.tier, c.host, 50);
    }
    assert_eq!(counts, [10, 10]);
    r.entry(12, 2, 500., 150.);
    r.entry(13, 3, 600., 24.);
    r.entry(14, 3, 450., 24.);
    let mut served = Vec::new();
    while let Some(c) = r.check(0) {
        r.meter.charge(c.tier, c.host, 100);
        served.push((c.id, c.host));
        r.delete(c.id);
    }
    assert_eq!(served.len(), 5);
    assert_ne!(served[2].1, served[3].1);
}
#[test]
fn small_scroll_and_unchanged_yields_are_local_in_a_large_queue() {
    let mut s = base();
    s.active = Some(3);
    s.direction = [1, 0];
    let mut r = Rig::new(s);
    for i in 0..4096 {
        r.entry(100 + i, 1, 20., 1500. + i as f64 * 90.);
    }
    r.entry(1, 3, 22., 35.);
    r.entry(2, 3, 72., 35.);
    r.expect(1, Tier::Visible);
    let before = r.fast.stats.classifications;
    let mut s = r.scene.clone();
    s.hosts.get_mut(&3).unwrap().offset[0] += 32.;
    r.observe(s);
    r.expect(2, Tier::Visible);
    let after = r.fast.stats.classifications;
    assert!(after - before <= 2, "{}", after - before);
    for _ in 0..12 {
        assert!(matches!(r.fast.next(0, &r.meter), Next::Selected(Some(_))));
    }
    assert_eq!(r.fast.stats.classifications, after);
    eprintln!(
        "local scroll: {} owner classifications among {} owners",
        after - before,
        r.owners.len()
    );
}
#[test]
fn arbitrary_visible_depth_and_bounded_speculation() {
    let mut s = base();
    for i in 4..22 {
        s.hosts.insert(
            i,
            h(
                i,
                Some(if i == 4 { 3 } else { i - 1 }),
                rect([8., 24., 44., 55.]),
                0,
                0.,
            ),
        );
    }
    let mut r = Rig::new(s);
    r.entry(1, 21, 19., 29.);
    r.expect(1, Tier::Visible);
}
#[test]
fn incomplete_slices_and_stale_completions_keep_a_single_ticket() {
    let mut r = Rig::new(base());
    r.entry(2, 1, 5., 50.);
    r.entry(3, 1, 5., 175.);
    let mut cursor = BTreeMap::from([(2, 0), (3, 0)]);
    let mut serve = |r: &mut Rig| {
        let c = r.check(0).unwrap();
        let count = cursor.get_mut(&c.id).unwrap();
        *count += 1;
        (c.id, *count)
    };
    assert_eq!(serve(&mut r), (2, 1));
    let mut scene = r.scene.clone();
    scene.hosts.get_mut(&1).unwrap().offset[1] += 150.;
    r.observe(scene);
    assert_eq!(serve(&mut r), (3, 1));
    let mut scene = r.scene.clone();
    scene.hosts.get_mut(&1).unwrap().offset[1] -= 150.;
    r.observe(scene);
    assert_eq!(serve(&mut r), (2, 2));
    r.job(4, &[2], 1, Status::Waiting(Wake::Settlement(42)));
    assert!(!r.fast.signal(4, 1, 1, Wake::Fence(42)));
    assert!(!r.fast.signal(4, 99, 1, Wake::Settlement(42)));
    assert!(r.fast.signal(4, 1, 1, Wake::Settlement(42)));
    assert_eq!(r.fast.outcome(4), Some(Status::Runnable));
    r.job(5, &[2], 2, Status::Failed(Failure::MissingProducer));
    assert_eq!(
        r.fast.outcome(5),
        Some(Status::Failed(Failure::MissingProducer))
    );
    r.job(6, &[], 2, Status::Runnable);
    assert_eq!(
        r.fast.outcome(6),
        Some(Status::Failed(Failure::MissingOwner))
    );
}
#[test]
fn many_transformed_and_clipped_routes_agree_owner_by_owner() {
    let mut seed = 127u64;
    let mut n = |max| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 32) % (max as u64)) as f64
    };
    for _ in 0..120 {
        let mut s = base();
        s.direction = [0, if n(2) == 0. { -1 } else { 1 }];
        let y = n(180) - 40.;
        let sh = s.hosts.get_mut(&2).unwrap();
        sh.bounds = rect([8., y, 88., y + 40.]);
        sh.basis = [0.85, 0.25, -0.25, 0.85];
        sh.clip = Some(rect([n(30), y + 3., 82., y + 32.]));
        sh.travel = [n(110) - 55., 0.];
        s.hosts.get_mut(&1).unwrap().travel = [0., n(160) - 60.];
        let plan = super::regions::Plan::build(&s, Some(2), MOUNT_LEAD_VIEWPORTS);
        let mut slow = Reference::new(&s);
        for _ in 0..60 {
            let b = box_at(n(230) - 65., n(240) - 70.) + s.bias(Some(2));
            let o = Owner {
                bounds: Some(b),
                epoch: 1,
                domain: Some(2),
            };
            let (tier, minority, distance, _) = slow.owner(&o);
            assert_eq!(
                plan.admission_priority(b),
                (tier, minority, distance),
                "screen bounds {:?}",
                b - s.bias(Some(2))
            );
        }
    }
}
#[test]
fn retiring_the_last_consumer_clears_current_and_pending_owner_ranks() {
    for dirty in [false, true] {
        let mut r = Rig::new(base());
        r.entry(10, 1, 12., 20.);
        r.entry(20, 1, 12., 150.);
        r.expect(10, Tier::Visible);
        if dirty {
            r.owner(10, Some(1), Some(box_at(12., 560.)));
        }
        let before = r.fast.stats.classifications;
        r.delete(10);
        r.owners.remove(&10);
        r.fast.remove_owner(10);
        r.expect(20, Tier::Leading);
        assert_eq!(r.fast.stats.classifications, before);

        // Registration can precede the new geometry observation.
        r.job(10, &[10], 0, Status::Runnable);
        r.expect(20, Tier::Leading);
        r.owner(10, Some(3), Some(box_at(15., 35.)));
        r.expect(10, Tier::Visible);
    }
}

#[test]
fn removing_an_owner_with_live_consumers_repairs_shared_tickets() {
    let mut r = Rig::new(base());
    r.entry(10, 1, 12., 20.);
    r.owner(11, Some(1), Some(box_at(12., 150.)));
    r.job(12, &[10, 11], 0, Status::Runnable);
    r.expect(10, Tier::Visible);
    r.owners.remove(&10);
    r.fast.remove_owner(10);
    assert_eq!(r.fast.next(0, &r.meter), Next::Refresh);
    r.expect(12, Tier::Leading);
    r.owner(10, Some(3), Some(box_at(15., 35.)));
    r.expect(10, Tier::Visible);
}

#[test]
fn pending_remote_index_work_cannot_hold_an_already_proven_visible_winner() {
    let mut r = Rig::new(base());
    r.entry(1, 1, 2., 20.);
    r.expect(1, Tier::Visible);
    r.entry(2, 1, 20., 1300.);
    assert!(matches!(r.fast.next(0,&r.meter),Next::Selected(Some(c)) if c.id==1));
    r.owner(2, Some(1), Some(box_at(20., 22.)));
    assert_eq!(r.fast.next(0, &r.meter), Next::Refresh);
    r.fast.settle(1);
    r.expect(1, Tier::Visible);
}

#[test]
fn visible_portion_reranks_waiting_work_on_nested_scroll_and_reversal() {
    let mut initial = Scene::new(rect([0., 0., 100., 100.]));
    initial.hosts.insert(1, h(1, None, initial.viewport, 1, 0.));
    initial
        .hosts
        .insert(2, h(2, Some(1), rect([10., 80., 90., 180.]), 0, 0.));
    let mut rig = Rig::new(initial.clone());
    rig.owner(10, Some(2), Some(rect([10., 80., 90., 180.])));
    rig.job(10, &[10], 0, Status::Runnable);
    rig.owner(20, Some(1), Some(rect([40., 65., 70., 85.])));
    rig.job(20, &[20], 0, Status::Runnable);
    rig.expect(20, Tier::Visible);
    let mut scrolled = initial.clone();
    scrolled.hosts.get_mut(&1).unwrap().offset[1] = 80.;
    scrolled.hosts.get_mut(&2).unwrap().bounds = rect([10., 0., 90., 100.]);
    rig.observe(scrolled);
    rig.expect(10, Tier::Visible);
    rig.observe(initial);
    rig.expect(20, Tier::Visible);
    rig.delete(20);
    rig.entry(30, 1, 40., 140.);
    let edge = rig.check(0).unwrap();
    assert_eq!(
        (edge.id, edge.tier, edge.minority_visible),
        (10, Tier::Visible, true)
    );
}

#[test]
fn oversized_content_and_small_controls_can_both_fill_their_visible_share() {
    let mut scene = base();
    let mut rig = Rig::new(scene.clone());
    rig.owner(1, Some(3), Some(rect([5., -200., 55., 300.])));
    rig.job(1, &[1], 0, Status::Runnable);
    rig.owner(2, None, Some(rect([70., 1., 71., 2.])));
    rig.job(2, &[2], 0, Status::Runnable);
    // This oversized item covers the full 50 × 40 nested viewport.
    rig.expect(1, Tier::Visible);
    assert!(!rig.check(0).unwrap().minority_visible);
    scene.hosts.get_mut(&3).unwrap().clip = Some(rect([5., 20., 55., 40.]));
    rig.observe(scene.clone());
    rig.expect(1, Tier::Visible); // exactly half is sufficient
    scene.hosts.get_mut(&3).unwrap().clip = Some(rect([5., 20., 55., 30.]));
    rig.observe(scene);
    rig.expect(2, Tier::Visible);
    // A measurement serving both owes its visible consumer the stronger rank.
    rig.job(0, &[1, 2], 0, Status::Runnable);
    rig.expect(0, Tier::Visible);
}

#[test]
fn oldest_edge_progress_survives_fresh_group_work_and_empty_grants() {
    let mut r = Rig::new(base());
    r.entry(1, 1, 20., 20.);
    r.entry(2, 1, 20., 99.);
    r.entry(3, 1, 20., 99.);
    r.entry(4, 3, 54., 50.);
    r.entry(5, 1, 20., 99.);
    r.entry(6, 1, 20., 99.);
    // New work inherits an older group's priority on normal turns.
    for id in [3, 4] {
        let mut newer = r.jobs[&id].clone();
        newer.age = 0;
        r.update(id, newer);
    }
    for grant in 1..=32 {
        for _ in 0..3 {
            r.meter.begin_grant();
        }
        if grant == 32 {
            // The oldest remaining edge item moves fully into view before service.
            r.owner(5, Some(1), Some(box_at(20., 20.)));
        }
        let first = r.check(0).unwrap();
        let expected = match grant {
            8 => 2,
            16 => 3,
            24 => 4,
            32 => 6,
            _ => 1,
        };
        assert_eq!(first.id, expected);
        r.meter.charge(first.tier, first.host, 100);
        if expected != 1 {
            r.delete(expected);
        }
        r.expect(1, Tier::Visible);
    }
}

#[test]
fn mount_lead_tracks_the_active_heading_and_keeps_the_tile_region() {
    let mut scene = base();
    let owner_band = |scene: &Scene, y, lead| {
        let plan = regions::Plan::build(scene, Some(1), lead);
        plan.tier(box_at(20., y) + plan.bias)
    };
    scene.hosts.get_mut(&1).unwrap().travel = [0., 70.];
    assert_eq!(owner_band(&scene, 120., 0.), Tier::Leading);
    assert_eq!(owner_band(&scene, 220., 0.), Tier::Forward);
    assert_eq!(
        owner_band(&scene, 220., MOUNT_LEAD_VIEWPORTS),
        Tier::Leading
    );
    assert_eq!(
        owner_band(&scene, 302., MOUNT_LEAD_VIEWPORTS),
        Tier::Forward
    );
    scene.direction = [0, -1];
    scene.hosts.get_mut(&1).unwrap().travel = [0., -70.];
    assert_ne!(
        owner_band(&scene, 220., MOUNT_LEAD_VIEWPORTS),
        Tier::Leading
    );
    assert_eq!(
        owner_band(&scene, -150., MOUNT_LEAD_VIEWPORTS),
        Tier::Leading
    );
    scene.direction = [0, 0];
    scene.hosts.get_mut(&1).unwrap().travel = [0., 0.];
    assert_eq!(owner_band(&scene, -140., 0.), Tier::Remote);
    assert_eq!(
        owner_band(&scene, -140., MOUNT_LEAD_VIEWPORTS),
        Tier::OtherWarm
    );
    assert_eq!(
        owner_band(&scene, 240., MOUNT_LEAD_VIEWPORTS),
        Tier::OtherWarm
    );
    assert_eq!(owner_band(&scene, 254., MOUNT_LEAD_VIEWPORTS), Tier::Remote);
    // At the start, the entire extra viewport of mounting lead is available ahead.
    scene.hosts.get_mut(&1).unwrap().offset[1] = 0.;
    assert_eq!(owner_band(&scene, 350., 0.), Tier::Remote);
    let mut r = Rig::new(scene);
    r.entry(10, 1, 20., 350.);
    r.entry(11, 1, 20., 402.);
    // This item needs both an outer scroll and a horizontal scroll inside its shelf.
    r.entry(12, 2, 120., 145.);
    r.expect(10, Tier::OtherWarm);
    r.delete(10);
    r.expect(12, Tier::NestedWarm);
    r.delete(12);
    r.expect(11, Tier::Remote);
}
