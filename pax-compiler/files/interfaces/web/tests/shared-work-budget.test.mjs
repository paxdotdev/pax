import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';
const source = readFileSync(new URL('../src/utils/shared-work-budget.ts', import.meta.url), 'utf8');
const module = {exports:{}};
vm.runInNewContext(transformSync(source, {loader:'ts',format:'cjs'}).code, {module,exports:module.exports});
const {SharedWorkBudget} = module.exports;
test('deferred mounts share the remaining allowance with startup and drawing', () => {
    const frames = [];
    let time = 0;
    const budget = new SharedWorkBudget(4, () => time, job => frames.push(job));
    budget.charge(0, 2);
    assert.equal(frames.length, 0);
    budget.run(3, grant => { time += grant; });
    budget.charge(1.5, 1);
    assert.equal(budget.remaining, 0);
    assert.equal(budget.scrolling.remaining, 1.5);
    assert.equal(frames.length, 1);
    frames.shift()();
    assert.equal(budget.remaining, 4);
});
test('applications share an allowance and an overrun delays subsequent work until the next frame', () => {
    let time=0; const frames=[];
    const budget=new SharedWorkBudget(4,()=>time,fn=>frames.push(fn));
    budget.run(3, available=>{assert.equal(available,3);time+=2;});
    budget.run(4, available=>{assert.equal(available,2);time+=3;});
    assert.equal(budget.remaining,0);
    assert.equal(frames.length,1);
    frames.shift()();assert.equal(budget.remaining,4);
});
test('a failed work item still consumes its elapsed time', () => {
    let time=0;
    const budget=new SharedWorkBudget(4,()=>time,()=>{});
    assert.throws(()=>budget.run(4,()=>{time+=3;throw Error('work failed');}));
    assert.equal(budget.remaining,1);
});

test('scrolling hosts share elapsed work without extending a resting host or refilling on a reversal', () => {
    let time = 0;
    const frames = [], events = [];
    const budget = new SharedWorkBudget(4, () => time, job => frames.push(job));
    budget.observe(event => events.push(event));
    budget.run(3, grant => { time += grant; });
    assert.equal(budget.scrolling.remaining, 3);
    budget.scrolling.run(2, grant => { time += grant; });
    assert.equal(events.at(-1).remainingMs, 1);
    assert.equal(budget.remaining, 0);
    budget.scrolling.run(6, grant => { assert.equal(grant, 1); time += 2; });
    assert.equal(budget.scrolling.remaining, 0);
    assert.equal(frames.length, 1);
    frames.shift()();
    assert.equal(budget.remaining, 4);
    assert.equal(budget.scrolling.remaining, 6);
});

test('capture observes work and reset without changing frame admission or retaining stopped observers', () => {
    let time=0; const frames=[], events=[];
    const budget=new SharedWorkBudget(4,()=>time,fn=>frames.push(fn));
    const stop=budget.observe(event=>events.push(event));
    budget.run(3,available=>{assert.equal(available,3);time+=7;});
    assert.equal(budget.remaining,0);
    assert.equal(events[0].event,'shared-budget-work');
    assert.equal(events[0].elapsedMs,7);
    assert.equal(events[0].grantedMs,3);
    assert.equal(frames.length,1);
    time=20;frames.shift()();
    assert.equal(events[1].event,'shared-budget-reset');
    assert.equal(events[1].at,20);
    assert.equal(budget.remaining,4);
    stop();budget.run(3,()=>{time+=2;});frames.shift()();
    assert.equal(events.length,2);
});
