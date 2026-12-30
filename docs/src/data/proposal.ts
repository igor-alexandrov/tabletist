import { cli } from '../lib/cli';
type Step = { step: string; app: string; shell: string; shot: string; alt: string; text: string; line: string; frame: [number, number, number]; mark?: [number, number, number, number]; state?: [string, string]; bar?: boolean };
// `mark` outlines the order in the picture: left, top, width and height, in
// percent of it. `line` starts the matching line of the transcript.
export const steps: Step[] = [
	{ step: 'Query', shot: 'story-log', frame: [1.25, 1, 0], mark: [20.4, 35.4, 54.3, 3.2], app: 'Both calls are in the log. Open one to read it.', shell: 'Find the order, then look at its columns.',
		alt: 'The log of agent calls, with two calls from the command line, a description of orders and the query, which is selected with its values 5 and 50 and its 2 rows', text: cli('story-query') + '\n\n' + cli('story-describe'), line: '12 │' },
	{ step: 'Propose', shot: 'story-pending', frame: [1.5, 0.58, 0.76], mark: [22.35, 62.8, 25.2, 2.9], state: ['amber', 'Pending'], app: 'The change arrives with its reason.', shell: 'Submit a new phone number. Nothing is written.',
		alt: 'A proposed change to one order, waiting: where it writes, who sent it and why', line: '   "key"', text: `$ cat change.json
{"reason": "The customer gave a new number",
 "changes": [{"op": "update", "table": "orders",
   "key": {"id": 12}, "set": {"phone": "+1 555 0112"}}]}

${cli('story-propose', { command: "tabletist propose 'Bookshop · dev' \\\n  --json-stdin --format json < change.json" })}` },
	{ step: 'Review', shot: 'story-review', frame: [1.5, 0.58, 0.529], mark: [22.1, 45, 28, 2.6], bar: true, state: ['amber', 'Pending'], app: 'Check the row and the SQL. Approve or reject.', shell: 'Ask where the proposal stands.',
		alt: 'The review of the change: the order before and after, and the statements that will run', text: cli('story-status'), line: 'status' },
	{ step: 'Approved', shot: 'story-saved', frame: [1.5, 0.58, 0.76], mark: [20.1, 90.7, 11, 3.4], state: ['green', 'Approved'], app: 'One row, written in one transaction.', shell: 'Read the outcome and the new value.',
		alt: 'The same proposal after approval: Saved, 1 row written', text: cli('story-outcome') + '\n\n' + cli('story-after'), line: '12 │' },
];
