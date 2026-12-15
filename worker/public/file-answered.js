// Resolves once the PC has answered a drop (an ACCEPT of one of its files) or the drop has ended.
// The camera stays still until then: the PC checks the view the drop's point was taken in when the
// first offer arrives, and the offer follows the drop after the files are read.
const ENDED = new Set(["done", "failed", "cancelled"]);

export function dropAnswered(client, ids = []) {
  return new Promise(resolve => {
    const check = () => {
      const rows = client.rows.filter(row => ids.includes(row.id));
      if (rows.length && !rows.some(row => row.accepted || ENDED.has(row.state))) return;
      clearInterval(timer);
      resolve();
    };
    const timer = setInterval(check, 25);
    check();
  });
}
