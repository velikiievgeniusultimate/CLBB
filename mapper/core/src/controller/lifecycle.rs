use super::*;

const ALDOUS_SKILLS: [(&str, i32); 3] = [("skill:0", 6410), ("skill:1", 6420), ("skill:2", 6430)];

impl Controller {
    pub(crate) fn intrinsic_direction_attack(&self,b:&Button)->bool {
        b.kind == "attack" && b.slot == "attack" && b.aimType == 2
            && matches!((self.heroId_, b.skillId), (71 | 110, 7100 | 107100 | 207100) | (105 | 110, 10500))
    }
    pub(crate) fn aimed_attack(&self,b:&Button)->bool {
        b.kind=="attack" && b.slot=="attack" && (b.aimType==3 || self.intrinsic_direction_attack(b))
    }
    pub(crate) fn same_intrinsic_attack(&self,old:&Button,new:&Button)->bool {
        self.intrinsic_direction_attack(old) && self.intrinsic_direction_attack(new)
    }
    pub(crate) fn tap_only(&self,b: &Button) -> bool {
        (b.kind == "match_ui" && b.slot == "match:statistics")
            || (b.kind == "item" && b.slot == "item:active" && b.skillId == 25790)
            || (b.kind == "assist" && matches!((b.slot.as_str(),b.skillId), ("ally:mathilda",10224)|("ally:johnson",303260)))
            || (b.kind == "upgrade"
            && (0..4).contains(&b.index)
            && b.slot == format!("upgrade:{}", b.index))
            || (b.kind == "quick_buy" && b.slot == "shop:quick")
            || Self::is_arrival(b)
            || (b.kind == "attack"
                && ["attack", "attack:minion", "attack:tower"].contains(&b.slot.as_str())
                && !self.aimed_attack(b))
            || (b.kind == "extra" && ["extra:0", "extra:1"].contains(&b.slot.as_str()))
    }
    pub(crate) fn is_retribution(b: &Button) -> bool {
        b.kind == "extra" && b.slot == "extra:2" && matches!(b.skillId, 20020 | 20150)
    }
    pub(crate) fn is_arrival(b: &Button) -> bool {
        b.kind == "extra" && b.slot == "extra:2" && b.skillId == 20160
    }
    pub(crate) fn request_arrival_cancel(&mut self, host: &mut impl Host, key: i32) {
        let Some(mut button) = self.find_button("extra:2").filter(|b| {
            b.available && Self::is_arrival(b) && self.cooldownSeen_
                && self.cooldown_block(b, 0).is_empty() && self.cooldown_variant(b) == 20245
        }).cloned() else { return };
        if self.auxiliaryTaps_.iter().any(|tap| tap.cooldownSlot == button.slot) {
            return;
        }
        button.castMode = 1;
        button.key = key;
        self.begin_auxiliary_tap(host, &button);
    }
    pub(crate) fn measured_direction_skill_id(&self, b: &Button) -> i32 {
        if b.aimType == 2 {
            let variant = self.active_variant(b);
            if variant > 0 { variant } else { b.skillId }
        } else if Self::is_retribution(b) {
            b.skillId
        } else if self.heroId_ == 25 && b.skillId == 2520 {
            2520
        } else {
            0
        }
    }
    pub(crate) fn active_variant(&self, b: &Button) -> i32 {
        if self.now_ - self.skillVariantSampleNs_ > 100_000_000 {
            return 0;
        }
        self.skillVariants_
            .iter()
            .find(|v| v.slot == b.slot && v.base == b.skillId)
            .map(|v| v.active)
            .unwrap_or(0)
    }
    pub(crate) fn current_config_slot(&self, b: &Button) -> String {
        let variant = self.active_variant(b);
        if b.kind == "skill" && b.slot != "valentina:return" && variant > 0 && variant != b.skillId {
            format!("{}:{variant}", b.slot)
        } else { b.slot.clone() }
    }
    pub(crate) fn refresh_bindings(&mut self, host: &mut impl Host) {
        for i in 0..self.buttons_.len() {
            let config = self.current_config_slot(&self.buttons_[i]);
            let binding = host.binding(self.heroId_, &self.buttons_[i], &config);
            let b = &mut self.buttons_[i];
            b.key = binding.key;
            b.castMode = binding.cast_mode;
            b.stopMovement = binding.stop_movement;
        }
    }
    pub(crate) fn request_pointer_flush(&mut self, host: &mut impl Host) {
        if self.manualTouch_ >= 0
            || (self.ready() && (self.skillTouch_ >= 0 || self.movementHeld_ || self.movementAuto_))
        {
            host.timer(Timer::Pointer, Some(1));
        }
    }
    pub(crate) fn update_pointer(&mut self, host: &mut impl Host, p: Point) {
        if !finite(p) {
            return;
        }
        self.pointer_ = bounded(p);
        self.pointerUpdates_ += 1;
        self.request_pointer_flush(host)
    }
    pub(crate) fn move_skill(
        &mut self,
        host: &mut impl Host,
        mut next: Point,
        command_cell: bool,
    ) -> bool {
        if self.skillTouch_ < 0 || !finite(next) {
            return false;
        }
        if command_cell {
            // Only generated joystick commands can continue outside the view.
            // Native geometry is at most a fraction of a screen; reject a
            // corrupt producer rather than silently changing its direction.
            if !(-1. ..=2.).contains(&next.x) || !(-1. ..=2.).contains(&next.y) {
                return false;
            }
            let p = self.pixels(next);
            next = self.skill_normalized(Point {
                x: p.x.round() + 0.5,
                y: p.y.round() + 0.5,
            });
        } else {
            next = bounded(next);
        }
        if distance(self.skillPoint_, next) < 1e-8 {
            return true;
        }
        if !host.move_touch(self.skillTouch_, next) {
            return false;
        }
        self.sync_clock(host);
        self.skillPoint_ = next;
        self.record_skill_touch(next, false, false);
        self.trace(host, "touch_sent", "move");
        if command_cell {
            self.skillEchoPending_ = true;
            self.request_pointer_flush(host)
        }
        true
    }
    pub(crate) fn flush_pointer(&mut self, host: &mut impl Host) {
        host.timer(Timer::Pointer, None);
        if self.manualTouch_ >= 0
            && distance(self.manualPoint_, self.pointer_) >= 1e-8
            && host.move_touch(self.manualTouch_, self.pointer_)
        {
            self.manualPoint_ = self.pointer_;
        }
        if !self.ready() {
            return;
        }
        self.pointerFlushes_ += 1;
        let before = self.touchSequence_;
        if self.skillTouch_ >= 0
            && !self.skillCancelPending_
            && self.skillBehavior_ == SkillBehavior::Direction
        {
            if let Some(p) = self.direction_point(host) {
                if !self.send_direction(host, p) {
                    self.finish_skill(host, true);
                    return;
                }
            }
        }
        if self.skillTouch_>=0&&!self.skillCancelPending_&&self.skillBehavior_==SkillBehavior::Selection {
            if !self.send_selection(host){self.selection_transport_failed(host,"selection_pointer_move_delivery_failed");return;}
        }
        if self.skillTouch_ >= 0
            && !self.skillCancelPending_
            && !self.qDragArming_
            && self.skillBehavior_ == SkillBehavior::Range
            && self.aimReady_
            && self.frameActiveSlot_ == self.activeSlot_
        {
            if let Some(desired) = self.desired_solver_world(host) {
                self.traceDesired_ = desired;
                self.traceDesiredValid_ = true;
                let predicted = if self.verified_direct_class() {
                    self.direct_.predict(desired)
                } else {
                    self.solver_
                        .predict(desired, self.solverCenter_, self.solverRadius_)
                };
                if let Some(p) = predicted {
                    if self.move_skill(host, self.skill_normalized(p), true) {
                        self.skillMoved_.restart(self.now_);
                        if self.pendingRelease_
                            && self.verified_direct_class()
                            && self.direct_.ready != 0
                            && self.pendingGoalSequence_ == 0
                        {
                            if host.move_touch(self.skillTouch_, self.skillPoint_) {
                                self.sync_clock(host);
                                self.record_skill_touch(self.skillPoint_, false, true);
                                self.pendingGoalSequence_ = self.touchSequence_;
                                self.pendingGoalTime_ = self
                                    .causal_
                                    .latest()
                                    .map(|s| s.time_ns)
                                    .unwrap_or(self.now_);
                                self.pendingGoalSource_ = self.logicalSource_.clone();
                                self.pendingGoalSkill_ = self.aimSkillId_;
                                self.pendingGoalCenter_ = self.pixels(self.joystickCenter_);
                                self.pendingGoalRadius_ = self.radius_pixels(self.joystickRadius_);
                                self.pendingGoalRange_ = self.direct_.world_range;
                                self.trace(host, "pending_goal", "await_same_cast_command_ack");
                            } else {
                                self.finish_skill(host, true);
                                return;
                            }
                        }
                    }
                }
            }
        }
        if self.movementHeld_ || self.movementAuto_ {
            self.update_movement(host, false)
        }
        if self.skillTouch_ >= 0
            && !self.skillCancelPending_
            && self.skillEchoPending_
            &&(self.skillBehavior_!=SkillBehavior::Selection||self.selection_echo_allowed())
            && before == self.touchSequence_
        {
            self.skillEchoPending_ = false;
            if !host.move_touch(self.skillTouch_, self.skillPoint_) {
                if self.skillBehavior_ == SkillBehavior::Selection {
                    self.selection_transport_failed(host, "selection_pointer_echo_delivery_failed");
                } else {
                    self.finish_skill(host, true);
                }
                return;
            }
            self.sync_clock(host);
            self.record_skill_touch(self.skillPoint_, true, false);
            self.trace(host, "touch_echo", "zero_velocity");
        }
        self.trace(host, "pointer_flush", "latest_value");
    }
    pub(crate) fn cooldown_variant(&self, b: &Button) -> i32 {
        let variant = self.active_variant(b);
        if variant > 0 {
            return variant;
        }
        self.cooldownState_
            .buttons
            .iter()
            .take(self.cooldownState_.count.min(32) as usize)
            .find(|r| {
                r.slot.as_str() == b.slot
                    && r.base_skill_id.int() == b.skillId
                    && r.active_skill_id.int() > 0
            })
            .map(|r| r.active_skill_id.int())
            .unwrap_or(b.skillId)
    }
    pub(crate) fn observe_aldous_transitions(&mut self, frame: &snapshot::Frame) {
        if self.heroId_ != 64 { return; }
        let Some(tick) = super::charge_lifecycle::game_clock(frame.game_clock_ms) else { return };
        for ((slot, base), transition) in ALDOUS_SKILLS.into_iter().zip(&mut self.aldousTransitions_) {
            let Some(pending) = transition else { continue };
            if self.skillVariantSampleStartNs_ < pending.released_ns { continue; }
            let mut rows = self.skillVariants_.iter().filter(|v| v.slot == slot && v.base == base);
            let Some(row) = rows.next().filter(|_| rows.next().is_none()) else { continue };
            // A changed form or a positive lock hands control to the native
            // gate. If the cast never takes effect, allow retries after two
            // advancing ticks following the first fresh observation.
            if row.active <= 0 { continue; }
            if row.active != pending.form || row.cast_locked == Some(true) {
                *transition = None;
            } else if row.cast_locked == Some(false) && pending.last_tick != Some(tick) {
                pending.last_tick = Some(tick);
                pending.unchanged_ticks += 1;
                if pending.unchanged_ticks == 3 { *transition = None; }
            }
        }
    }

    fn remember_aldous_phase_release(&mut self, slot: &str, form: i32) {
        if self.heroId_ != 64 { return; }
        let expected = match form {
            6410 => 0,
            6420 | 6421 => 1,
            6430 | 6431 | 6437 => 2,
            _ => return,
        };
        if ALDOUS_SKILLS[expected].0 == slot {
            self.aldousTransitions_[expected] = Some(AldousPhaseTransition {
                released_ns: self.now_,
                form,
                last_tick: None,
                unchanged_ticks: 0,
            });
        }
    }

    pub(crate) fn cooldown_block(&self, b: &Button, minimum: i64) -> &'static str {
        if self.heroId_ == 64 && b.kind == "skill"
            && ALDOUS_SKILLS.into_iter().zip(self.aldousTransitions_).any(|((slot, base), pending)|
                b.slot == slot && b.skillId == base && pending.is_some())
        {
            return "await_native_phase_after_release";
        }
        // Only these verified forms treat the native cast lock as a hard
        // input gate. Other animation locks may allow buffered skills.
        let enhancement_forms: &[i32] = match (self.heroId_, b.slot.as_str(), b.skillId) {
            (1, "skill:0", 110) => &[111],    // Miya's split arrows.
            (18, "skill:0", 1810) => &[201812], // Layla's range buff after a hit.
            (22, "skill:2", 2250) => &[2254], // Freya's Valkyrie form.
            // Sun's first two skills share a clone lock. The first button
            // can already be locked before its icon/form switches.
            (27, "skill:0", 2710) => &[2710, 2705, 2708],
            (27, "skill:1", 2750) => &[2706, 2707],
            (27, "skill:3", 2730) => &[2709, 2739],
            // Odette's song locks both base spells without changing their IDs.
            (46, "skill:0", 4610) => &[4610],
            (46, "skill:1", 4620) => &[4620],
            // Zhask's control locks can span the normal and merged forms.
            (50, "skill:0", 5010) => &[5010, 5013],
            (50, "skill:2", 5030) => &[5030, 105040],
            (50, "skill:3", 5040) => &[5040, 5076],
            (54, "skill:0", 5410) => &[5417], // Jawhead's active missiles.
            (59, "skill:1", 5920) => &[5921], // Uranus's active shield.
            (61, "skill:0", 6110) => &[6110, 6150], // Chang'e's meteor channel.
            (64, "skill:0", 6410) => &[6417], // Aldous's enhanced attack.
            // Aldous: W is locked in flight and briefly after entering its
            // stance. E is locked while reveal hands over to target selection.
            (64, "skill:1", 6420) => &[6420, 6421],
            (64, "skill:2", 6430) => &[6430, 6431],
            // Leomord's icon stays on the HUD while the horse approaches
            // and while mounted, despite both forms being native-locked.
            (67, "skill:2", 6730) => &[206738, 6738],
            // Rough Waves locks these same buttons while Kadita is submerged.
            (75, "skill:0", 7510) => &[7510],
            (75, "skill:1", 7520) => &[7520],
            // X.Borg's base ultimate is disabled without Firaga Armor.
            (83, "skill:2", 8330) => &[8330],
            (93, "skill:1", 9320) => &[9320], // Atlas is already separated from his armor.
            (94, "skill:3", 9440) => &[109408], // Popol's ultimate is still active.
            (98, "skill:0", 9810) => &[209810], // Khaleed is still executing his first skill.
            (108, "skill:1", 10820) => &[10820, 10824], // Aulus's ultimate locks W.
            (123, "skill:0", 12310) => &[12370], // Cici's active yo-yo.
            (124, "skill:3", 12485) => &[2012498], // Combat disables Chip's portal selector.
            _ => &[],
        };
        if !enhancement_forms.is_empty()
            && self.skillVariantSampleStartNs_ >= minimum
            && self.skillVariantSampleStartNs_ > 0
            && self.skillVariantSampleNs_ >= self.skillVariantSampleStartNs_
            && self.skillVariantSampleNs_ <= self.now_
            && self.now_ - self.skillVariantSampleNs_ <= 100_000_000
        {
            let mut rows = self.skillVariants_.iter().filter(|v| v.slot == b.slot && v.base == b.skillId);
            if let Some(v) = rows.next()
                && enhancement_forms.contains(&v.active) && rows.next().is_none()
            {
                match v.cast_locked {
                    Some(true) => return "native_locked_enhancement",
                    None => return "unknown_enhancement_readiness",
                    Some(false) => {}
                }
            }
        }
        // The received Mathilda button has no native cooldown timer. Its
        // live widget owns availability; do not turn a missing timer into a lock.
        if (b.kind != "skill" && b.kind != "extra" && b.kind != "item") || !self.cooldownSeen_ {
            return "";
        }
        let s = &self.cooldownState_;
        let start = s.sample_start_ns.get(-1.);
        let end = s.sample_end_ns.get(-1.);
        let now = self.now_ as f64;
        if !s.ready.get()
            || !s.coherent.get()
            || s.source.as_str() != "VirtualButton.m_CdCoolDown"
            || s.token.as_str() != self.frameEpoch_
            || s.hero_id.int() != self.heroId_
            || !s.sample_start_ns.is_number()
            || !s.sample_end_ns.is_number()
            || !start.is_finite()
            || !end.is_finite()
            || end < start
            || end - start > 100e6
            || end > now + 10e6
        {
            return "unknown";
        }
        if minimum != 0 && start < (minimum as f64) {
            return "await_post_release_snapshot";
        }
        if now - end > 100e6 {
            return "stale";
        }
        let mut rows = s
            .buttons
            .iter()
            .take(s.count.min(32) as usize)
            .filter(|r| r.slot.as_str() == b.slot);
        let Some(r) = rows.next() else {
            return "unknown";
        };
        if rows.next().is_some()
            || !r.base_skill_id.is_number()
            || r.base_skill_id.value != b.skillId as f64
            || !r.active_skill_id.is_number()
            || r.active_skill_id.value != r.active_skill_id.int() as f64
            || r.active_skill_id.int() <= 0
            || r.active_skill_id.int() > MAX_SKILL_ID
        {
            return "unknown";
        }
        let variant = self.active_variant(b);
        if variant > 0 && variant != r.active_skill_id.int() {
            return "variant_unknown";
        }
        if start
            < *self
                .cooldownCasts_
                .get(&format!("{}:{}", b.slot, r.active_skill_id.int()))
                .unwrap_or(&0) as f64
        {
            return "pre_cast_snapshot";
        }
        if r.resource_shortage.get() {
            return "insufficient_resource";
        }
        if !r.ready.get() || !r.on_cooldown.is_bool() {
            return "unknown";
        }
        if r.on_cooldown.get() { "active" } else { "" }
    }
    pub(crate) fn trace_cooldown_ignored(
        &mut self,
        host: &mut impl Host,
        b: &Button,
        key: i32,
        reason: &str,
    ) {
        self.cooldownTraceSlot_ = b.slot.clone();
        self.cooldownTraceKey_ = key;
        self.cooldownTraceVariant_ = self.cooldown_variant(b);
        self.trace(host, "cooldown_ignored", reason)
    }
    pub(crate) fn mark_cooldown_cast(&mut self, slot: &str, variant: i32) {
        if !slot.is_empty() && variant > 0 {
            self.cooldownCasts_
                .insert(format!("{slot}:{variant}"), self.now_);
        }
    }
    pub(crate) fn capture_skill_intent(&self, host: &mut impl Host) -> SkillIntent {
        let mut r = SkillIntent {
            pointer: self.pointer_,
            worldResolver: host.capture_pointer_world(self.pointer_),
            ..SkillIntent::default()
        };
        if r.worldResolver == 0 {
            if let Some(w) = host.pointer_world(self.pointer_).filter(|p| finite(*p)) {
                r.world = w;
                r.worldValid = true
            }
        }
        if self.frameCameraReady_ {
            if let Some(w) = host.ground_world(self.pointer_).filter(|p| finite(*p)) {
                let delta = w - self.frameHero_;
                let length = delta.length();
                if length > 1e-8 {
                    r.direction = delta / length;
                    r.directionValid = true
                }
            }
        }
        if self.selectionHeroSampleNs_>0&&self.now_-self.selectionHeroSampleNs_<=100_000_000 {
            let d=self.pixels(self.pointer_-self.selectionHeroScreen_);let n=d.length();
            if finite(d)&&n>1e-8 {r.screenDirection=d/n;r.screenDirectionValid=true;}
        }
        r
    }
    pub(crate) fn drop_intent(host: &mut impl Host, intent: &SkillIntent) {
        if intent.worldResolver != 0 {
            host.release_resolver(intent.worldResolver)
        }
    }
    pub(crate) fn apply_skill_intent(&mut self, host: &mut impl Host, intent: SkillIntent) {
        if self.skillBehavior_ == SkillBehavior::Tap {
            Self::drop_intent(host, &intent);
            return;
        }
        if self.skillBehavior_==SkillBehavior::Selection {
            let pointer=self.pointer_;self.pointer_=intent.pointer;
            self.freeze_selection_intent(host);self.pointer_=pointer;
            self.selection_.frozen_direction=intent.screenDirectionValid.then_some(intent.screenDirection);
            Self::drop_intent(host,&intent);
            return;
        }
        self.pendingRelease_ = true;
        self.pendingPointer_ = intent.pointer;
        self.pendingGoalSequence_ = 0;
        self.directionGoalSequence_ = 0;
        self.pendingWorld_ = intent.world;
        self.pendingWorldValid_ = intent.worldValid;
        if self.pendingWorldResolver_ != 0 {
            host.release_resolver(self.pendingWorldResolver_)
        }
        self.pendingWorldResolver_ = intent.worldResolver;
        self.pendingDirection_ = intent.direction;
        self.pendingDirectionValid_ = intent.directionValid && !self.aims_yve_crystal();
        self.releaseRequested_.restart(self.now_);
    }
    pub(crate) fn clear_queued_skills(&mut self, host: &mut impl Host, reason: &str) {
        if self.queuedSkills_.is_empty() {
            return;
        }
        self.trace(host, "skill_queue", reason);
        for request in self.queuedSkills_.drain(..) {
            Self::drop_intent(host, &request.down);
            Self::drop_intent(host, &request.up);
        }
    }
    fn kagura_w_cast_lock(&self) -> Option<bool> {
        if self.skillVariantSampleNs_ == 0 || self.now_ - self.skillVariantSampleNs_ > 100_000_000 {
            return None;
        }
        self.skillVariants_
            .iter()
            .find(|v| v.slot == "skill:1" && v.base == 2520 && matches!(v.active, 2520 | 2521))
            .and_then(|v| v.cast_locked)
    }
    pub(crate) fn waiting_for_kagura_w(&self, b: &Button) -> bool {
        self.heroId_ == 25 && b.slot == "skill:1" && b.skillId == 2520 && self.kaguraThrow_.is_some()
    }
    fn is_selena_arrow(&self, b: &Button) -> bool {
        self.heroId_ == 63 && b.kind == "skill" && b.slot == "skill:1" && b.skillId == 6320
    }
    pub(crate) fn waiting_for_selena_arrow_follow(&self, b: &Button) -> bool {
        if !self.is_selena_arrow(b) || self.active_variant(b) != 6320 {
            return false;
        }
        let releasing = self.activeSlot_ == b.slot && self.skillCooldownVariant_ == 6320
            && self.pendingRelease_ && !self.skillCancelPending_;
        // The arrow appears after its 264 ms windup. Allow for publication
        // jitter, but start the held follow only when its native form arrives.
        let recently_released = self.cooldownCasts_.get("skill:1:6320")
            .is_some_and(|at| (0..350_000_000).contains(&(self.now_ - at)));
        releasing || recently_released
    }
    pub(crate) fn holding_selena_arrow_follow(&self) -> bool {
        self.heroId_ == 63 && self.activeSlot_ == "skill:1" && self.skillCooldownVariant_ == 206320
    }
    pub(crate) fn end_selena_arrow_follow(&mut self, host: &mut impl Host) {
        self.finish_skill_inner(host, false, Some("arrow_follow_end"));
    }
    pub(crate) fn observe_kagura_throw(&mut self, host: &mut impl Host) {
        let Some(mut transition) = self.kaguraThrow_ else { return };
        if self.skillVariantSampleStartNs_ < transition.released_ns {
            return;
        }
        match self.kagura_w_cast_lock() {
            Some(true) => {
                transition.observed_lock = true;
                self.kaguraThrow_ = Some(transition);
            }
            Some(false) if transition.observed_lock => {
                self.kaguraThrow_ = None;
                self.trace(host, "skill_queue", "kagura_w_unlocked");
            }
            // A transported Q may fail in-game or its short lock may go
            // unobserved. Require fresh unlocked data even on this path.
            Some(false) if self.skillVariantSampleStartNs_ - transition.released_ns >= 220_000_000 => {
                self.kaguraThrow_ = None;
                self.trace(host, "skill_queue", "kagura_w_unlocked_without_observed_lock");
            }
            _ => {}
        }
    }
    pub(crate) fn queue_skill(&mut self, host: &mut impl Host, b: &Button) {
        if self.queuedSkills_.len() >= 4 {
            self.trace(host, "skill_queue", "capacity_rejected_newest");
            self.set_status("F7: очередь навыков заполнена — новое нажатие пропущено");
            return;
        }
        let arrow_follow = self.is_selena_arrow(b)
            && (self.active_variant(b) == 206320 || self.waiting_for_selena_arrow_follow(b));
        let request = QueuedSkill {
            slot: b.slot.clone(),
            key: b.key,
            baseSkill: b.skillId,
            held: true,
            requestedNs: self.now_,
            arrowFollow: arrow_follow,
            down: self.capture_skill_intent(host),
            ..QueuedSkill::default()
        };
        self.queuedSkills_.push(request);
        let reason = if arrow_follow { "queued_for_arrow_follow" }
            else if self.waiting_for_cable(b) { "queued_for_previous_cable_impact" }
            else if self.waiting_for_kagura_w(b) { "queued_for_kagura_w_unlock" } else { "queued_after_active_gesture" };
        self.trace(host, "skill_queue", reason);
        if self.skillTouch_ >= 0
            && !self.skillCancelPending_
            && !self.pendingRelease_
            && self.skillCastMode_ == 0
            && self.skillKeyHeld_
        {
            self.request_skill_cancel(host)
        }
    }
    pub(crate) fn dispatch_queued_skill(&mut self, host: &mut impl Host) {
        if self.queuedSkills_.is_empty() {
            return;
        }
        if self.now_ - self.queuedSkills_[0].requestedNs > 1_500_000_000 {
            self.clear_queued_skills(host, "expired");
            self.set_status("F7: очередь навыков устарела — отложенные нажатия пропущены");
            return;
        }
        if self.skillTouch_ >= 0
            || self.skillCancelPending_
            || self.coreSkill_ != 0
            || self.frameCoreSampleStartNs_ < self.lastSkillEndNs_
        {
            return;
        }
        while !self.queuedSkills_.is_empty() {
            let Some(b) = self.find_button(&self.queuedSkills_[0].slot).cloned() else {
                return;
            };
            if !b.available {
                return;
            }
            if self.queuedSkills_[0].arrowFollow {
                let held = self.queuedSkills_[0].held;
                if held && self.waiting_for_selena_arrow_follow(&b) {
                    return;
                }
                if !held || !self.is_selena_arrow(&b) || self.active_variant(&b) != 206320 {
                    let q = self.queuedSkills_.remove(0);
                    Self::drop_intent(host, &q.down);
                    Self::drop_intent(host, &q.up);
                    self.trace(host, "skill_queue", "arrow_follow_unavailable");
                    continue;
                }
            }
            if self.waiting_for_kagura_w(&b) || self.waiting_for_cable(&b) {
                return;
            }
            if self.classify_skill(&b) == SkillBehavior::AwaitVariant {
                return;
            }
            if self.heroId_ == 25
                && b.slot == "skill:1"
                && b.skillId == 2520
                && self.skillVariantSampleStartNs_ < self.lastSkillEndNs_
            {
                return;
            }
            if b.key != self.queuedSkills_[0].key
                || (self.heroId_ == 110 && b.skillId != self.queuedSkills_[0].baseSkill)
            {
                self.trace(host, "skill_queue", "binding_or_form_changed");
                let q = self.queuedSkills_.remove(0);
                if self.heroId_ == 110 && q.held {
                    self.contextIgnoredKeys_.insert(q.key);
                }
                Self::drop_intent(host, &q.down);
                Self::drop_intent(host, &q.up);
                self.set_status(
                    "F7: отложенная клавиша не соответствует текущему навыку — нажатие пропущено",
                );
                continue;
            }
            let cd = self.cooldown_block(&b, self.lastSkillEndNs_);
            if cd == "await_post_release_snapshot" {
                return;
            }
            if !cd.is_empty() {
                let q = self.queuedSkills_.remove(0);
                self.trace_cooldown_ignored(host, &b, q.key, cd);
                if q.held {
                    self.cooldownIgnoredKeys_.insert(q.key);
                }
                Self::drop_intent(host, &q.down);
                Self::drop_intent(host, &q.up);
                continue;
            }
            let q = self.queuedSkills_.remove(0);
            if !self.begin_skill(host, &b) {
                Self::drop_intent(host, &q.down);
                Self::drop_intent(host, &q.up);
                self.clear_queued_skills(host, "dispatch_failed");
                return;
            }
            self.skillKeyHeld_ = q.held;
            if self.skillCastMode_ == 1 {
                Self::drop_intent(host, &q.up);
                self.apply_skill_intent(host, q.down)
            } else if !q.held {
                Self::drop_intent(host, &q.down);
                self.apply_skill_intent(host, q.up)
            } else {
                Self::drop_intent(host, &q.down);
                Self::drop_intent(host, &q.up)
            }
            self.trace(host, "skill_queue", "dispatched_with_fresh_form");
            return;
        }
    }
    pub(crate) fn begin_skill(&mut self, host: &mut impl Host, b: &Button) -> bool {
        if self.skillCancelPending_ || self.skillTouch_ >= 0 {
            return false;
        }
        if self.classify_skill(b)==SkillBehavior::Selection {
            if let Some(reason)=self.selection_start_rejection(b) {
                if self.physicalKeys_.contains(&b.key) { self.auxiliaryHeldKeys_.insert(b.key); }
                self.trace(host,"selection_start_rejected",reason);
                return false;
            }
        }
        let variant = self.cooldown_variant(b);
        let arrow_follow = self.is_selena_arrow(b) && variant == 206320;
        let state_forbidden = self.state_forbidden(b, variant, 0) == Some(true);
        self.flush_pointer(host);
        if b.stopMovement && !arrow_follow && self.classify_skill(b) != SkillBehavior::AwaitVariant {
            self.finish_movement(host, "")
        }
        let id = host.begin(b.press);
        if id < 0 {
            self.set_status("F7: не удалось начать касание навыка");
            return false;
        }
        self.sync_clock(host);
        self.qDragArming_ = false;
        self.qDragArmRetries_ = 0;
        self.qDragArmFirstSequence_ = 0;
        self.qDragRecompute_ = false;
        self.qDragRecomputeUsed_ = false;
        self.qDragMismatchSinceNs_ = 0;
        self.qDragArmSentNs_ = 0;
        self.qDragArmSkill_ = 0;
        self.qDragArmSource_.clear();
        self.skillDownPoint_ = b.press;
        self.reset_accepted_input();
        self.castStartedNs_ = self.now_;
        self.skillTouch_ = id;
        self.skillPoint_ = b.press;
        self.record_skill_touch(b.press, false, false);
        self.activeSlot_ = b.slot.clone();
        self.skillKey_ = b.key;
        self.skillCastMode_ = match b.castMode {
            _ if arrow_follow => 0,
            2 if Self::is_retribution(b) => 1,
            3 if Self::is_retribution(b) => 0,
            mode => mode,
        };
        self.skillKeyHeld_ = true;
        self.skillCooldownVariant_ = variant;
        self.activeConfigSlot_ = self.current_config_slot(b);
        self.skillBindingVariant_ = if self.heroId_ == 25 && b.skillId == 2520 {
            self.active_variant(b)
        } else {
            0
        };
        self.skillBehavior_ = if arrow_follow { SkillBehavior::Tap } else { self.classify_skill(b) };
        self.directionGeometryFresh_ = false;
        self.directionCone_ = None;
        self.pendingDirectionValid_ = false;
        self.skillStarted_.restart(self.now_);
        self.skillMoved_.invalidate();
        self.solver_.reset();
        self.direct_.reset();
        self.pendingGoalSequence_ = 0;
        self.pendingRelease_ = false;
        self.pendingWorldValid_ = false;
        if self.pendingWorldResolver_ != 0 {
            host.release_resolver(self.pendingWorldResolver_)
        }
        self.pendingWorldResolver_ = 0;
        self.releaseRequested_.invalidate();
        self.skillNudged_ = false;
        self.skillExpectedAim_ = false;
        self.skillActivationObserved_ = false;
        self.xborgFormOwned_ = false;
        self.skillStateForbiddenAtDown_ = state_forbidden;
        self.traceDesiredValid_ = false;
        self.observedSkillId_ = 0;
        self.solverRadius_ = 0.;
        self.armingDistance_ = 0.;
        self.warmAttempted_ = false;
        self.startupArmed_ = self.skillBehavior_ == SkillBehavior::Range;
        self.startupMayActivate_ = self.coreSkill_ == 0;
        self.arm_selection(b);
        if self.skillBehavior_ == SkillBehavior::Tap && self.skillCastMode_ == 1 {
            host.timer(Timer::Tap, Some(16))
        }
        if self.skillCastMode_ == 1
            && (self.skillBehavior_ == SkillBehavior::Direction
                || self.skillBehavior_ == SkillBehavior::AwaitVariant)
        {
            self.freeze_direction_intent(host)
        }
        if self.skillCastMode_==1&&self.skillBehavior_==SkillBehavior::Selection {
            self.freeze_selection_intent(host);
        }
        self.arm_charge_gesture(b);
        self.arm_native_lock(b);
        self.changed_ = true;
        true
    }
    fn state_forbidden(&self, b: &Button, variant: i32, minimum: i64) -> Option<bool> {
        if b.kind != "skill"
            || variant <= 0
            || self.skillVariantSampleNs_ <= 0
            || self.skillVariantSampleStartNs_ < minimum
            || self.now_ - self.skillVariantSampleNs_ > 100_000_000
        {
            return None;
        }
        self.skillVariants_.iter()
            .find(|v| v.slot == b.slot && v.base == b.skillId && v.active == variant)
            .and_then(|v| v.state_forbidden)
    }
    pub(crate) fn finish_rejected_range(&mut self, host: &mut impl Host) -> bool {
        // StateForbid alone is not a generic admission gate: buffered skills
        // may legitimately be pressed during another animation (e.g. Ling R).
        // Require an ordinary range release, a forbid already present at DOWN,
        // and fresh proof that this exact form never claimed any game UI/input.
        if self.skillTouch_ < 0
            || self.skillKeyHeld_
            || self.skillCancelPending_
            || self.skillCastMode_ != 0
            || self.skillBehavior_ != SkillBehavior::Range
            || !self.skillStateForbiddenAtDown_
            || self.skillActivationObserved_
            || self.touchSequence_ != 1
            || self.skillNudged_
            || self.qDragArming_
            || self.provisionalStartup_
            || self.coreSkill_ != 0
            || !self.frameActiveSlot_.is_empty()
            || self.frameCoreSampleStartNs_ < self.castStartedNs_
            || self.lastFrameNs_ <= 0
            || self.now_ - self.lastFrameNs_ > 100_000_000
        {
            return false;
        }
        let Some(button) = self.find_button(&self.activeSlot_) else { return false };
        if self.state_forbidden(button, self.skillCooldownVariant_, self.castStartedNs_) != Some(true) {
            return false;
        }
        self.trace(host, "range_rejected", "state_forbidden_without_ui_capture");
        self.finish_skill(host, true);
        true
    }
    pub(super) fn end_revoked_skill(&mut self, host: &mut impl Host, reason: &str) -> bool {
        if self.skillCancelSentNs_ == 0 {
            let Some(point) = self.selection_cancel_point() else { return false };
            if !self.send_skill_cancel_point(host, point) {
                return false;
            }
        }
        if self.skillKeyHeld_ && !self.queuedSkills_.iter().any(|q| q.key == self.skillKey_ && q.held) {
            self.cooldownIgnoredKeys_.insert(self.skillKey_);
        }
        // Lift one retired finger at the cancel point and retain newer intents.
        self.finish_skill_inner(host, false, Some(reason));
        true
    }

    pub(super) fn observe_xborg_armor_change(&mut self, host: &mut impl Host, frame: &snapshot::Frame) {
        if self.heroId_ != 83 || self.skillTouch_ < 0
            || self.skillBehavior_ != SkillBehavior::Direction
            || self.frameCoreSampleStartNs_ < self.castStartedNs_
        {
            return;
        }
        let Some(button) = self.find_button(&self.activeSlot_) else { return };
        let replacement = match (button.slot.as_str(), button.skillId, self.skillCooldownVariant_) {
            ("skill:0", 8310, 8310) => 8315,
            ("skill:0", 8310, 8315) => 8310,
            ("skill:1", 8320, 8320) => 8325,
            ("skill:1", 8320, 8325) => 8320,
            _ => return,
        };
        let current = self.active_variant(button);
        if self.frameActiveSlot_ == self.activeSlot_ && self.coreSkill_ == self.skillCooldownVariant_ {
            self.xborgFormOwned_ = true;
        }
        if self.xborgFormOwned_
            && frame.ui.active_slot.present == 1 && frame.ui.active_slot.size == 0
            && frame.skill_id.is_number() && frame.skill_id.value == 0.
            && self.skillVariantSampleStartNs_ >= self.castStartedNs_
            && current == replacement
        {
            // Armor changes close the old aim while retaining the same HUD
            // button and base ID. That vanished preview cannot ACK a cancel.
            self.end_revoked_skill(host, "xborg_armor_form_changed");
        }
    }

    pub(crate) fn finish_skill(&mut self, host: &mut impl Host, cancel: bool) {
        self.finish_skill_inner(host, cancel, None);
    }
    pub(crate) fn finish_auto_completed_charge(&mut self, host: &mut impl Host) {
        self.finish_skill_inner(host, false, Some("auto_completed"));
    }
    pub(crate) fn finish_auto_completed_selection(&mut self, host: &mut impl Host) {
        self.finish_skill_inner(host, false, Some("auto_completed"));
    }
    pub(super) fn end_unconfirmed_cable(&mut self, host: &mut impl Host) {
        self.finish_skill_inner(host, false, Some("cable_capture_unavailable_end_at_last_point"));
    }
    pub(super) fn finish_skill_inner(&mut self, host: &mut impl Host, cancel: bool, end_at_last_point: Option<&str>) {
        let cast = !cancel && end_at_last_point.is_none();
        host.timer(Timer::Tap, None);
        if cancel && !(self.skillCancelPending_ && self.skillCancelAcknowledged_) {
            self.clear_queued_skills(host, "predecessor_aborted")
        }
        if !cast {
            self.skillEchoPending_ = false
        }
        if self.skillTouch_ >= 0 {
            if cast {
                let finishing = self.skillTouch_;
                self.flush_pointer(host);
                if self.skillTouch_ != finishing
                    || (self.skillBehavior_ == SkillBehavior::Selection && self.skillCancelPending_)
                {
                    return;
                }
            }
            self.trace(host, "release", if let Some(reason) = end_at_last_point { reason } else if cancel { "cancel" }
                else if self.skillBehavior_==SkillBehavior::Selection {"selection_up_after_ui_ack"} else { "cast" });
            if cancel && !self.skillCancelPending_ {
                if let Some(point) = self.selection_cancel_point() {
                    self.move_skill(host, point, false);
                }
            }
            host.end(self.skillTouch_, self.skillPoint_);
            self.sync_clock(host);
            self.lastSkillEndNs_ = self.now_;
            if self.heroId_ == 17 {
                let chained = cast && self.activeSlot_ == "skill:1"
                    && self.skillCastMode_ == 0 && self.skillCooldownVariant_ == 1723;
                self.cableChain_.finish(chained, self.now_);
            }
            if self.heroId_ == 25 && self.activeSlot_ == "skill:0" {
                self.kaguraThrow_ = (cast
                    && self.skillCooldownVariant_ == 2510
                    && self.kagura_w_cast_lock().is_some())
                .then_some(KaguraThrowTransition {
                    released_ns: self.now_,
                    observed_lock: false,
                });
            }
            if cast {
                let slot = self.activeSlot_.clone();
                self.mark_cooldown_cast(&slot, self.skillCooldownVariant_);
                self.remember_aldous_phase_release(&slot, self.skillCooldownVariant_)
            }
        }
        self.skillCooldownVariant_ = 0;
        self.selection_=Default::default();
        self.chargeGesture_ = None;
        self.skillActivationObserved_ = false;
        self.xborgFormOwned_ = false;
        self.skillStateForbiddenAtDown_ = false;
        self.nativeLock_ = None;
        self.skillCancelPending_ = false;
        self.skillCancelAcknowledged_ = false;
        self.skillCancelSentNs_ = 0;
        self.qDragArming_ = false;
        self.qDragArmRetries_ = 0;
        self.qDragArmFirstSequence_ = 0;
        self.qDragRecompute_ = false;
        self.qDragRecomputeUsed_ = false;
        self.qDragMismatchSinceNs_ = 0;
        self.qDragArmSentNs_ = 0;
        self.qDragArmSkill_ = 0;
        self.qDragArmSource_.clear();
        self.skillEchoPending_ = false;
        self.skillTouch_ = -1;
        self.direct_.reset();
        self.pendingGoalSequence_ = 0;
        self.provisionalStartup_ = false;
        self.startupArmed_ = false;
        self.directionGeometryFresh_ = false;
        self.directionCone_ = None;
        self.pendingDirectionValid_ = false;
        self.skillBehavior_ = SkillBehavior::Range;
        self.reset_accepted_input();
        self.pendingRelease_ = false;
        self.pendingWorldValid_ = false;
        if self.pendingWorldResolver_ != 0 {
            host.release_resolver(self.pendingWorldResolver_)
        }
        self.pendingWorldResolver_ = 0;
        self.releaseRequested_.invalidate();
        self.skillKey_ = 0;
        self.skillKeyHeld_ = false;
        self.activeSlot_.clear();
        self.activeConfigSlot_.clear();
        self.skillBindingVariant_ = 0;
        self.solver_.reset();
        self.skillStarted_.invalidate();
        self.skillMoved_.invalidate();
    }
    pub(crate) fn request_skill_cancel(&mut self, host: &mut impl Host) {
        // Aimed basic attacks have no native cancel gesture. Never enter the
        // cancel-ACK wait or move their contact onto a skill cancel button.
        if self.activeSlot_ == "attack" || self.skillTouch_ < 0 || self.skillCancelPending_ {
            return;
        }
        if self.holding_selena_arrow_follow() {
            self.end_selena_arrow_follow(host);
            return;
        }
        self.charge_cancel_requested();
        self.skillCancelPending_ = true;
        self.skillCancelAcknowledged_ = false;
        self.skillCancelSentNs_ = 0;
        host.timer(Timer::Tap, None);
        self.skillEchoPending_ = false;
        self.selection_.goal_sequence=0;
        self.startupArmed_ = false;
        self.pendingRelease_ = false;
        self.pendingWorldValid_ = false;
        if self.pendingWorldResolver_ != 0 {
            host.release_resolver(self.pendingWorldResolver_)
        }
        self.pendingWorldResolver_ = 0;
        self.releaseRequested_.invalidate();
        // Retribution and Execute also require this native cancel gesture:
        // ACTION_CANCEL on their touch can be interpreted as a normal cast.
        if let Some(point) = self.selection_cancel_point() {
            if !self.send_skill_cancel_point(host, point) {
                if self.skillBehavior_ == SkillBehavior::Selection {
                    self.selection_transport_failed(host, "selection_cancel_move_delivery_failed");
                } else {
                    self.finish_skill(host, true);
                }
                return;
            }
            self.skillCancelSentNs_ = self.now_;
        }
        self.trace(host, "cancel_requested", "await_native_cancel_flag");
        self.set_status("F7: ожидаю подтверждение отмены навыка")
    }
    pub(crate) fn sample_skill_cancel(&mut self, host: &mut impl Host, f: &snapshot::Frame) {
        self.skillCancelAcknowledged_ = false;
        let cancel_pending = self.skillCancelPending_;
        let since = if cancel_pending {
            self.skillCancelSentNs_
        } else if self.awaiting_cable_direction() {
            self.releaseRequested_.0.unwrap_or(0)
        } else {
            return;
        };
        if since <= 0 || self.skillTouch_ < 0 {
            return;
        }
        if self.skillBehavior_ == SkillBehavior::Selection && self.selection_.kind == 2 {
            if self.selection_target_cancel_ack(f) {
                self.skillCancelAcknowledged_ = true;
                self.trace(host, "cancel_acknowledged", "owned_target_cancel_flag_and_exact_native_touch");
            }
            return;
        }
        let Some(b) = self.find_button(&self.activeSlot_) else {
            return;
        };
        let s = &f.cancel_state;
        // Applying Crescent during an existing meteor channel can replace
        // stop6196 with normal6170 while Q remains channel-locked. The native
        // stop contract is revoked: even a direct cross gesture produces no
        // cancel flag. Its UP at the cross leaves the channel intact. Do not
        // hold the rest of the mapper hostage waiting for an impossible ACK.
        if cancel_pending && self.revoked_chang_e_stop(s) {
            self.trace(host, "cancel_contact_revoked", "chang_e_midchannel_shield_replaced_stop");
            self.finish_skill(host, true);
            return;
        }
        if self.skillBehavior_==SkillBehavior::Selection&&!self.selection_cancel_owner(b,f){return;}
        let start = s.sample_start_ns.get(-1.);
        let end = s.sample_end_ns.get(-1.);
        let now = self.now_ as f64;
        if !s.ready.get()
            || !s.coherent.get()
            || s.source.as_str() != self.selection_cancel_source()
            || !f.token_string.get()
            || !f.token_nonempty.get()
            || s.token.as_str() != self.frameEpoch_
            || s.hero_id.int() != self.heroId_
            || !s.cancelled.is_bool()
            || !s.sample_start_ns.is_number()
            || !s.sample_end_ns.is_number()
            || !start.is_finite()
            || !end.is_finite()
            || start < since as f64
            || end < start
            || end - start > 100e6
            || now - end > 100e6
            || end > now + 10e6
        {
            return;
        }
        let same_skill = s.base_skill_id.int() == b.skillId;
        if same_skill && self.cable_form_expired(b, f, since) {
            // The owned recast disappeared. Lift only its finger at the
            // cancel position, keeping movement and the queued inputs alive.
            self.end_revoked_skill(host, "cancelled_cable_form_expired");
            return;
        }
        if !cancel_pending { return; }
        if same_skill && s.slot.as_str() == self.activeSlot_ && s.cancelled.get() {
            self.skillCancelAcknowledged_ = true;
            self.trace(host, "cancel_acknowledged", "native_cancel_flag_after_move");
        } else if (self.heroId_, b.skillId, b.slot.as_str(), self.skillCooldownVariant_) == (130, 13030, "skill:2", 13030)
            && self.skillStateForbiddenAtDown_ && !self.skillKeyHeld_ && !self.skillActivationObserved_
            && matches!(self.skillBehavior_, SkillBehavior::Range | SkillBehavior::Direction)
            && self.touchSequence_ == 2 && !s.cancelled.get()
            && s.slot.present == 1 && s.slot.size == 0 && s.base_skill_id.int() == 13000
            && f.ui.active_slot.present == 1 && f.ui.active_slot.size == 0
            && f.skill_id.is_number() && f.skill_id.value == 0.
            && self.frameCoreSampleStartNs_ >= since + 100_000_000
            && self.state_forbidden(b, 13030, since) == Some(false)
        {
            // Obsidia's blocked ultimate never owned the HUD. Its lock has
            // expired and the cancel reader still identifies the basic attack.
            self.end_revoked_skill(host, "obsidia_unclaimed_ultimate_at_cancel");
        } else if self.heroId_ == 33
            && b.kind == "skill"
            && matches!((b.slot.as_str(), b.skillId), ("skill:0", 3310) | ("skill:2", 3330))
            && self.skillBehavior_ == SkillBehavior::Direction
            && !self.skillKeyHeld_ && !self.skillActivationObserved_
            && self.touchSequence_ == 2
            && self.coreSkill_ == 0 && self.frameActiveSlot_.is_empty()
            && s.slot.as_str().is_empty() && !s.cancelled.get()
            && self.frameCoreSampleStartNs_ >= self.skillCancelSentNs_ + 100_000_000
        {
            // DOWN and cancel MOVE reached the game without opening a skill
            // preview. Release just that touch and let the queued skill run.
            self.finish_skill_inner(host, false, Some("cancelled_unclaimed_cyclops_skill"));
        }
    }
    fn revoked_chang_e_stop(&self, s: &snapshot::CancelState) -> bool {
        if self.heroId_ != 61 || self.activeSlot_ != "skill:2"
            || self.skillCooldownVariant_ != 6196 || self.skillBehavior_ != SkillBehavior::Tap
            || !self.skillCancelPending_ || self.skillTouch_ < 0 || self.skillCancelSentNs_ <= 0
            || self.skillVariantSampleStartNs_ < self.skillCancelSentNs_
            || self.skillVariantSampleNs_ < self.skillVariantSampleStartNs_
            || self.now_ - self.skillVariantSampleNs_ > 100_000_000
            || self.skillVariantSampleNs_ > self.now_ + 10_000_000
        { return false; }
        let start=s.sample_start_ns.get(-1.);let end=s.sample_end_ns.get(-1.);
        let owned=s.ready.get() && s.coherent.get()
            && s.source.as_str()=="UIKeySkill.bCancelSkill" && s.token.as_str()==self.frameEpoch_
            && s.hero_id.is_number() && s.hero_id.value==61.
            && s.slot.as_str()=="skill:2" && s.base_skill_id.is_number() && s.base_skill_id.value==6130.
            && s.cancelled.is_bool() && !s.cancelled.get()
            && s.sample_start_ns.is_number() && s.sample_end_ns.is_number()
            && start.is_finite() && end.is_finite() && start>=self.skillCancelSentNs_ as f64
            && end>=start && end-start<=100e6 && self.now_ as f64-end<=100e6
            && end<=self.now_ as f64+10e6;
        owned && self.skillVariants_.iter().any(|v|v.slot=="skill:2" && v.base==6130
            && v.active==6170 && v.cast_locked==Some(false) && v.state_forbidden==Some(false))
            && self.skillVariants_.iter().any(|v|v.slot=="skill:0" && v.base==6110
                && v.active==6150 && v.cast_locked==Some(true) && v.state_forbidden==Some(false))
    }
    pub(crate) fn finish_manual(&mut self, host: &mut impl Host) {
        if self.manualTouch_ >= 0 {
            host.end(self.manualTouch_, self.manualPoint_)
        }
        self.manualTouch_ = -1
    }
    pub(crate) fn begin_auxiliary_tap(&mut self, host: &mut impl Host, b: &Button) {
        if !b.available || self.auxiliaryTaps_.len() + self.auxiliaryHolds_.len() >= 8
            || self.auxiliaryTaps_.iter().any(|t|t.key==b.key && t.cancelRequested) {
            return;
        }
        let id = host.begin(b.press);
        if id < 0 {
            return;
        }
        let variant = if matches!(b.kind.as_str(), "extra" | "item" | "assist") {
            self.cooldown_variant(b)
        } else {
            0
        };
        self.sync_clock(host);
        self.auxiliaryTaps_.push(AuxiliaryTap {
            id,
            key: b.key,
            point: b.press,
            until: if b.castMode == 1 { self.now_ + 16_000_000 } else { i64::MAX },
            cooldownSlot: if matches!(b.kind.as_str(), "extra" | "item" | "assist") {
                b.slot.clone()
            } else {
                String::new()
            },
            cooldownVariant: variant,
            cancelSkill: if matches!(b.kind.as_str(),"item"|"assist") { b.skillId } else { variant },
            hero:self.heroId_,epoch:self.frameEpoch_.clone(),cancelRequested:false,cancelSentNs:0,
        });
        if b.castMode == 1 { host.timer(Timer::Auxiliary, Some(16)); }
    }
    pub(crate) fn expire_auxiliary_taps(&mut self, host: &mut impl Host) {
        for i in (0..self.auxiliaryTaps_.len()).rev() {
            if self.auxiliaryTaps_[i].until <= self.now_ {
                let tap = self.auxiliaryTaps_.remove(i);
                host.end(tap.id, tap.point);
                self.sync_clock(host);
                self.mark_cooldown_cast(&tap.cooldownSlot, tap.cooldownVariant)
            }
        }
        if let Some(next) = self.auxiliaryTaps_.iter().filter(|t| t.until != i64::MAX).map(|t| t.until).min() {
            host.timer(
                Timer::Auxiliary,
                Some(((next - self.now_ + 999_999) / 1_000_000).max(1)),
            )
        }
    }
    pub(crate) fn finish_auxiliary_taps(&mut self, host: &mut impl Host) {
        host.timer(Timer::Auxiliary, None);
        let taps = std::mem::take(&mut self.auxiliaryTaps_);
        for tap in taps {
            host.end(tap.id, tap.point);
            self.sync_clock(host);
            self.mark_cooldown_cast(&tap.cooldownSlot, tap.cooldownVariant)
        }
        self.auxiliaryHeldKeys_.clear();
        self.deferredItem_ = None;
    }
    pub(crate) fn release_all(&mut self, host: &mut impl Host) {
        self.tombstone_physical_inputs();
        self.abort_owned_context(host);
        host.timer(Timer::Pointer, None);
        self.clear_queued_skills(host, "lifecycle_reset");
        self.cooldownIgnoredKeys_.clear();
        self.finish_skill(host, true);
        self.kaguraThrow_ = None;
        self.cableChain_ = Default::default();
        self.finish_movement(host, "");
        self.finish_manual(host);
        self.finish_auxiliary_taps(host);
        self.finish_auxiliary_holds(host);
    }
    pub(crate) fn invalidate(&mut self, host: &mut impl Host, reason: &str) {
        self.tombstone_physical_inputs();
        self.abort_owned_context(host);
        self.clear_queued_skills(host, "telemetry_invalidated");
        self.cooldownIgnoredKeys_.clear();
        self.aldousTransitions_.fill(None);
        let was = self.ready_;
        self.finish_skill(host, true);
        self.kaguraThrow_ = None;
        self.cableChain_ = Default::default();
        self.finish_movement(host, "");
        self.finish_auxiliary_taps(host);
        self.finish_auxiliary_holds(host);
        self.ready_ = false;
        self.aimReady_ = false;
        self.directStartups_.clear();
        self.directRanges_.clear();
        self.frameCameraReady_ = false;
        self.skillVariants_.clear();
        self.skillVariantSampleNs_ = 0;
        self.set_status(if self.enabled_ {
            reason
        } else {
            "F7: автоматическое управление выключено"
        });
        if was {
            self.changed_ = true
        }
    }
}
#[cfg(test)]
mod transport_clock_tests {
    use super::*;
    fn meteor_text(value:&str)->snapshot::Text {
        let mut t=snapshot::Text::default();t.present=1;t.size=value.len() as u32;
        t.bytes[..value.len()].copy_from_slice(value.as_bytes());t
    }
    fn meteor_number(value:f64)->snapshot::Number {snapshot::Number{kind:1,value}}
    fn meteor_flag(value:bool)->snapshot::Flag {snapshot::Flag{value:value as i32}}
    fn meteor_stop_fixture()->(Controller,snapshot::CancelState) {
        let mut c=Controller::new();c.heroId_=61;c.activeSlot_="skill:2".into();
        c.skillCooldownVariant_=6196;c.skillBehavior_=SkillBehavior::Tap;c.skillCancelPending_=true;
        c.skillTouch_=1;c.skillCancelSentNs_=1_000_000_000;c.now_=1_020_000_000;
        c.frameEpoch_="match61".into();c.skillVariantSampleStartNs_=1_010_000_000;
        c.skillVariantSampleNs_=1_019_000_000;
        c.skillVariants_=vec![SkillVariant{slot:"skill:2".into(),base:6130,active:6170,
            cast_locked:Some(false),state_forbidden:Some(false),..Default::default()},
            SkillVariant{slot:"skill:0".into(),base:6110,active:6150,cast_locked:Some(true),
                state_forbidden:Some(false),..Default::default()}];
        let s=snapshot::CancelState{ready:meteor_flag(true),coherent:meteor_flag(true),
            source:meteor_text("UIKeySkill.bCancelSkill"),token:meteor_text("match61"),
            hero_id:meteor_number(61.),slot:meteor_text("skill:2"),base_skill_id:meteor_number(6130.),
            cancelled:meteor_flag(false),sample_start_ns:meteor_number(1_010_000_000.),
            sample_end_ns:meteor_number(1_019_000_000.)};(c,s)
    }
    #[test]
    fn revoked_meteor_stop_requires_exact_observed_channel_transition() {
        let(c,s)=meteor_stop_fixture();assert!(c.revoked_chang_e_stop(&s));
        for hero in [9,13,21,22,25,26,31,40,43,47,55,56,73,77,78,83,84,90,95,97,104,118,122,126,127,131,133] {
            let(mut c,s)=meteor_stop_fixture();c.heroId_=hero;assert!(!c.revoked_chang_e_stop(&s));
        }
        for active in [6130,6146,6196,0] {let(mut c,s)=meteor_stop_fixture();c.skillVariants_[0].active=active;assert!(!c.revoked_chang_e_stop(&s));}
        for lock in [None,Some(false)] {let(mut c,s)=meteor_stop_fixture();c.skillVariants_[1].cast_locked=lock;assert!(!c.revoked_chang_e_stop(&s));}
        let(mut c,s)=meteor_stop_fixture();c.skillCooldownVariant_=6146;assert!(!c.revoked_chang_e_stop(&s));
        let(mut c,s)=meteor_stop_fixture();c.skillBehavior_=SkillBehavior::Direction;assert!(!c.revoked_chang_e_stop(&s));
        let(mut c,s)=meteor_stop_fixture();c.skillCancelPending_=false;assert!(!c.revoked_chang_e_stop(&s));
    }
    #[test]
    fn revoked_meteor_stop_releases_at_cross_without_fabricating_native_ack() {
        let(mut c,s)=meteor_stop_fixture();
        c.buttons_.push(Button{slot:"skill:2".into(),skillId:6130,..Default::default()});
        c.skillPoint_=Point::new(0.8347,0.4171);
        let mut f=snapshot::Frame::default();f.cancel_state=s;
        let mut host=ClockHost{now:1_020_000_000,pointer_deadline:None};
        c.sample_skill_cancel(&mut host,&f);
        assert_eq!(c.skillTouch_,-1);assert!(!c.skillCancelPending_);
        assert!(!c.skillCancelAcknowledged_);assert_eq!(c.skillPoint_,Point::new(0.8347,0.4171));
    }
    #[test]
    fn revoked_meteor_stop_rejects_stale_foreign_and_unknown_cancel_state() {
        for case in 0..11 {
            let(mut c,mut s)=meteor_stop_fixture();
            match case {
                0=>s.token=meteor_text("foreign"),1=>s.slot=meteor_text("skill:1"),
                2=>s.base_skill_id=meteor_number(6120.),3=>s.cancelled.value=-1,
                4=>s.sample_start_ns=meteor_number(999_000_000.),5=>s.sample_end_ns=meteor_number(f64::NAN),
                6=>c.skillVariantSampleStartNs_=999_000_000,7=>c.now_+=200_000_000,
                8=>s.coherent.value=0,9=>s.hero_id=meteor_number(61.5),_=>s.cancelled.value=1,
            }
            assert!(!c.revoked_chang_e_stop(&s),"case {case}");
        }
    }

    struct ClockHost {
        now: i64,
        pointer_deadline: Option<i64>,
    }
    impl Host for ClockHost {
        fn clock_ns(&mut self) -> Option<i64> {
            Some(self.now)
        }
        fn begin(&mut self, _: Point) -> i32 {
            self.now = 200;
            7
        }
        fn move_touch(&mut self, _: i32, _: Point) -> bool {
            self.now = 300;
            true
        }
        fn end(&mut self, _: i32, _: Point) {
            self.now = 400
        }
        fn pointer_world(&mut self, _: Point) -> Option<Point> {
            None
        }
        fn ground_world(&mut self, _: Point) -> Option<Point> {
            None
        }
        fn movement_direction(&mut self, _: Point) -> Option<Point> {
            None
        }
        fn hero_world(&mut self) -> Option<Point> {
            None
        }
        fn pointer_world_at_plane(&mut self, _: Point, _: f64) -> Option<Point> {
            None
        }
        fn capture_pointer_world(&mut self, _: Point) -> u64 {
            0
        }
        fn resolve_world(&mut self, _: u64) -> Option<Point> {
            None
        }
        fn release_resolver(&mut self, _: u64) {}
        fn navigation(&mut self, _: Point, _: Point, _: bool) -> Result<Vec<Point>, String> {
            Err(String::new())
        }
        fn binding(&mut self, _: i32, _: &Button, _: &str) -> host::Binding {
            host::Binding::default()
        }
        fn cancel_key(&mut self, _: i32) -> i32 {
            84
        }
        fn timer(&mut self, timer: Timer, delay: Option<i64>) {
            if let Timer::Pointer = timer {
                match delay {
                    None => self.pointer_deadline = None,
                    Some(ms) if self.pointer_deadline.is_none() => {
                        self.pointer_deadline = Some(self.now + ms * 1_000_000)
                    }
                    _ => {}
                }
            }
        }
        fn trace(&mut self, _: &Controller, _: &str, _: &str) {}
    }
    #[test]
    fn causal_commands_and_cooldown_boundaries_follow_actual_transport_return() {
        let mut c = Controller::new();
        c.now_ = 100;
        c.androidSize_ = Point::new(1000., 1000.);
        let mut host = ClockHost {
            now: 100,
            pointer_deadline: None,
        };
        let button = Button {
            slot: "skill:0".into(),
            kind: "skill".into(),
            skillId: 2510,
            press: Point::new(0.6, 0.8),
            available: true,
            ..Button::default()
        };
        assert!(c.begin_skill(&mut host, &button));
        assert_eq!(c.castStartedNs_, 200);
        assert_eq!(c.causal_.latest().unwrap().time_ns, 200);
        assert!(c.move_skill(&mut host, Point::new(0.7, 0.7), true));
        let command = c.causal_.latest().unwrap();
        assert_eq!(command.time_ns, 300);
        assert!(c.causal_.match_direction(command.pixels, 299).is_none());
        assert!(c.causal_.match_direction(command.pixels, 300).is_some());
        c.finish_skill(&mut host, false);
        assert_eq!(c.lastSkillEndNs_, 400);
        assert_eq!(c.cooldownCasts_.get("skill:0:2510"), Some(&400));
    }
    #[test]
    fn pointer_batch_uses_one_millisecond_oldest_deadline_and_latest_value() {
        let mut c = Controller::new();
        c.manualTouch_ = 7;
        c.now_ = 100_000_000;
        let mut host = ClockHost {
            now: c.now_,
            pointer_deadline: None,
        };
        c.update_pointer(&mut host, Point::new(0.2, 0.3));
        assert_eq!(host.pointer_deadline, Some(101_000_000));
        host.now = 100_800_000;
        c.now_ = host.now;
        c.update_pointer(&mut host, Point::new(0.8, 0.7));
        assert_eq!(host.pointer_deadline, Some(101_000_000));
        assert_eq!(c.pointer_, Point::new(0.8, 0.7));
    }
}
