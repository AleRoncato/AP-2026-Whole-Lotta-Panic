mod combat;
mod context;
mod exploration;
mod priorities;
mod state;
mod survival;
mod utility;

pub(crate) use context::DecisionContext;

use crate::agent::Action;
use crate::brain::combat::CombatModule;
use crate::brain::exploration::ExplorationModule;
use crate::brain::survival::SurvivalModule;
use priorities::{can_declare, is_in_critical_danger};
use state::State;
// Keep the temporary Action enum here until
// the shared protocol provides the official type.

pub(crate) const MAX_UTILITY: u32 = 1000;

#[derive(Debug, Clone, Copy)]
struct StateEvaluation {
    state: State,
    utility: u32,
}
pub(crate) trait DecisionModule {
    /*
    evaluate: ogni modulo gestisce degli stati; in base al contesto valuta con pesi concordati gli stati
    piu promettenti.
    TODO: dovremmo mettere che mantenere lo stato corrente ha peso maggiore altrimenti si rischia di cambiare stato ogni round.
    */
    fn evaluate(ctx: &DecisionContext<'_>, current: State, candidates: &mut Vec<StateEvaluation>);

    /*
    in base allo stato scelto il modulo relativo sceglie l'action migliore.
     */
    fn select_action(ctx: &DecisionContext<'_>, state: State) -> Action;
}

/// Strategic decision-making component.
#[derive(Debug, Default)]
pub(crate) struct Brain {
    state: State,
    // TODO: Utility configuration.
    // TODO: Strategic memory.
}

impl Brain {
    /// Selects one action for the current round.
    pub(crate) fn decide(&mut self, ctx: &DecisionContext<'_>) -> Action {
        if !ctx.has_time() {
            return Action::Hold;
        }

        if let Some(action) = self.update_state(ctx) {
            return action;
        }

        if !ctx.has_time() {
            return Action::Hold;
        }

        self.select_action(ctx)
    }

    /// Evaluates priorities and strategic objectives.
    fn update_state(&mut self, ctx: &DecisionContext<'_>) -> Option<Action> {
        // P0: siamo sul tesoro.
        if can_declare(ctx.trusted_treasure, ctx.snapshot.me().position()) {
            return Some(Action::Declare);
        }

        // P1: stiamo per morire.
        if is_in_critical_danger(ctx.world, ctx.snapshot) {
            self.state = State::Flee;
            return None;
        }

        let candidates = self.evaluate_states(ctx);

        if ctx.has_time() {
            //TODO per ora torna lo stato con peso piu alto valutato indipendentemente.
            self.state = utility::select_state(self.state, &candidates).unwrap_or_default();
        }

        None
    }

    /// Collects candidate objectives from each module.
    fn evaluate_states(&self, ctx: &DecisionContext<'_>) -> Vec<StateEvaluation> {
        let mut candidates = Vec::new();

        //lascerei survival come primo da valutare.
        if ctx.has_time() {
            SurvivalModule::evaluate(ctx, self.state, &mut candidates);
        }

        if ctx.has_time() {
            ExplorationModule::evaluate(ctx, self.state, &mut candidates);
        }

        if ctx.has_time() {
            CombatModule::evaluate(ctx, self.state, &mut candidates);
        }

        candidates
    }

    /// Executes the selected strategic objective.
    fn select_action(&self, ctx: &DecisionContext<'_>) -> Action {
        match self.state {
            State::Explore { .. } | State::GatherClue { .. } | State::ReachTreasure { .. } => {
                ExplorationModule::select_action(ctx, self.state)
            }

            State::Chase { .. } | State::Attack { .. } => CombatModule::select_action(ctx, self.state),

            State::Repair { .. } | State::Flee => SurvivalModule::select_action(ctx, self.state),
        }
    }
}
